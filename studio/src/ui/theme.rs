use crate::{
    app::Editor,
    state::{Accent, Appearance, Interface},
};
use bevy::{
    prelude::*,
    window::{PrimaryWindow, WindowTheme, WindowThemeChanged},
};
use bevy_egui::egui::{self, Color32, CornerRadius, FontId, Stroke, TextStyle};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

// Studio chrome, viewport and native task windows share the resolved appearance.
static ACCENT_INDEX: AtomicU8 = AtomicU8::new(0);
static DARK: AtomicBool = AtomicBool::new(true);

pub(crate) fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

pub(crate) fn apply_appearance(
    editor: Res<Editor>,
    primary: Query<(Entity, &Window), With<PrimaryWindow>>,
    mut changes: MessageReader<WindowThemeChanged>,
    mut current: Local<Option<WindowTheme>>,
    mut inputs: Query<&mut bevy_egui::EguiInput>,
) {
    let Ok((owner, window)) = primary.single() else {
        return;
    };
    // Bevy seeds this property from Winit when the window is created.
    // Later OS changes arrive as messages rather than modifying the property.
    if current.is_none() {
        *current = window.window_theme;
    }
    for change in changes.read().filter(|change| change.window == owner) {
        *current = Some(change.theme);
    }
    let theme = match editor.preferences.appearance {
        Appearance::Dark => egui::Theme::Dark,
        Appearance::Light => egui::Theme::Light,
        Appearance::System => match *current {
            Some(WindowTheme::Light) => egui::Theme::Light,
            Some(WindowTheme::Dark) | None => egui::Theme::Dark,
        },
    };
    ACCENT_INDEX.store(editor.preferences.interface.accent as u8, Ordering::Relaxed);
    DARK.store(theme == egui::Theme::Dark, Ordering::Relaxed);
    // bevy_egui consumes RawInput for each pass and does not supply a system theme.
    for mut input in &mut inputs {
        input.0.system_theme = Some(theme);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AccentRole {
    Foreground,
    Selection,
}

#[derive(Clone, Copy)]
pub struct ThemeColor {
    accent_role: Option<AccentRole>,
    light: Color32,
    dark: Color32,
}

impl ThemeColor {
    const fn rgb(light: u32, dark: u32) -> Self {
        const fn color(rgb: u32) -> Color32 {
            Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
        }

        Self {
            accent_role: None,
            light: color(light),
            dark: color(dark),
        }
    }

    fn for_theme(self, appearance: egui::Theme) -> Color32 {
        if let Some(role) = self.accent_role {
            let accent = Accent::ALL[usize::from(ACCENT_INDEX.load(Ordering::Relaxed))];
            if accent != Accent::Blue {
                let color = accent_color(accent, appearance);
                return if role == AccentRole::Selection {
                    (if appearance == egui::Theme::Dark {
                        SURFACE.dark
                    } else {
                        SURFACE.light
                    })
                    .lerp_to_gamma(
                        color,
                        if appearance == egui::Theme::Dark {
                            0.22
                        } else {
                            0.16
                        },
                    )
                } else {
                    color
                };
            }
        }
        match appearance {
            egui::Theme::Light => self.light,
            egui::Theme::Dark => self.dark,
        }
    }

    pub fn color(self) -> Color32 {
        self.for_theme(if is_dark() {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        })
    }
}

pub(crate) fn selected_button() -> Color32 {
    accent_color(
        Accent::ALL[usize::from(ACCENT_INDEX.load(Ordering::Relaxed))],
        egui::Theme::Light,
    )
}

pub(crate) fn accent_color(accent: Accent, appearance: egui::Theme) -> Color32 {
    let (light, dark) = match accent {
        Accent::Blue => (0x006899, 0x64caff),
        Accent::Violet => (0x7044af, 0xb49aec),
        Accent::Rose => (0xa53967, 0xe59bbd),
        Accent::Orange => (0x9b4919, 0xf2ab7b),
        Accent::Gold => (0x82600e, 0xe6c269),
        Accent::Green => (0x397142, 0x92d6a0),
        Accent::Teal => (0x16716b, 0x72ded3),
        Accent::Slate => (0x526479, 0xb5c4d6),
    };
    ThemeColor::rgb(light, dark).for_theme(appearance)
}

pub const CANVAS: ThemeColor = ThemeColor::rgb(0xffffff, 0x151e27);
pub const GRAPH_CANVAS: ThemeColor = ThemeColor::rgb(0xeff2f5, 0x151e27);
pub const SURFACE: ThemeColor = ThemeColor::rgb(0xffffff, 0x22262e);
pub const CHROME: ThemeColor = ThemeColor::rgb(0xe9eef2, 0x121a21);
pub const STRUCTURE: ThemeColor = ThemeColor::rgb(0xf5f8fa, 0x1b252e);
pub const PROPERTIES: ThemeColor = ThemeColor::rgb(0xf5f8fa, 0x1b252e);
pub const ANALYSIS: ThemeColor = ThemeColor::rgb(0xf5f8fa, 0x1b252e);
pub const CONSOLE: ThemeColor = ThemeColor::rgb(0xf3f5f8, 0x1d2027);
pub const STRUCTURE_HEADING: ThemeColor = ThemeColor::rgb(0x20252d, 0xe9ecf0);
pub const ANALYSIS_HEADING: ThemeColor = ThemeColor::rgb(0x20252d, 0xe9ecf0);
pub const PROPERTIES_HEADING: ThemeColor = ThemeColor::rgb(0x20252d, 0xe9ecf0);
pub const RAISED: ThemeColor = ThemeColor::rgb(0xd9e4ec, 0x273440);
pub const TREE_SELECTION: ThemeColor = ThemeColor {
    accent_role: Some(AccentRole::Selection),
    ..ThemeColor::rgb(0xd7ebf7, 0x113e56)
};
pub const SELECTED: ThemeColor = ThemeColor {
    accent_role: Some(AccentRole::Selection),
    ..ThemeColor::rgb(0xd7ebf7, 0x113e56)
};
pub const TEXT: ThemeColor = ThemeColor::rgb(0x20252d, 0xe9ecf0);
pub const SECONDARY: ThemeColor = ThemeColor::rgb(0x546779, 0xa7b9c9);
pub const ACCENT: ThemeColor = ThemeColor {
    accent_role: Some(AccentRole::Foreground),
    ..ThemeColor::rgb(0x006899, 0x64caff)
};
pub(crate) const SKETCH_LINK: ThemeColor = ThemeColor::rgb(0x693c92, 0xc6a0fa);
pub const DIVIDER: ThemeColor = ThemeColor::rgb(0xd5dae2, 0x373f4b);
pub const BORDER: ThemeColor = ThemeColor::rgb(0x8993a2, 0x7c8999);
pub const DISABLED: ThemeColor = ThemeColor::rgb(0x727a86, 0xa2a8b1);
pub const FOCUS: ThemeColor = ThemeColor {
    accent_role: Some(AccentRole::Foreground),
    ..ThemeColor::rgb(0x006899, 0x64caff)
};
pub const SUCCESS: ThemeColor = ThemeColor::rgb(0x23633d, 0x88d4a3);
pub const WARNING: ThemeColor = ThemeColor::rgb(0x754d08, 0xefca78);
pub const DESTRUCTIVE: ThemeColor = ThemeColor::rgb(0xfbe6e7, 0x553039);
pub const ERROR: ThemeColor = ThemeColor::rgb(0x9c2832, 0xffacad);
pub const INPUT: ThemeColor = ThemeColor::rgb(0xffffff, 0x2b3039);
/// Persistent document identity, independent of selection and execution state.
pub const fn document(kind: crate::source::Kind) -> ThemeColor {
    use crate::source::Kind;
    match kind {
        Kind::System => ThemeColor::rgb(0x005987, 0x68ceff),
        Kind::Component => ThemeColor::rgb(0x883b03, 0xffb779),
        Kind::Behavior => ThemeColor::rgb(0x61339c, 0xc6abff),
        Kind::Scene => ThemeColor::rgb(0x005d48, 0x63dfb4),
        Kind::Scenario => ThemeColor::rgb(0x902564, 0xffa1d0),
    }
}

pub const HOVER: ThemeColor = ThemeColor::rgb(0xe2e6eb, 0x2e343d);
pub const VIEWPORT_SURFACE: ThemeColor = ThemeColor {
    accent_role: None,
    light: Color32::from_rgba_unmultiplied_const(247, 248, 250, 245),
    dark: Color32::from_rgba_unmultiplied_const(33, 37, 43, 245),
};
pub const VIEWPORT_EDGE: ThemeColor = ThemeColor {
    accent_role: None,
    light: Color32::from_rgba_unmultiplied_const(42, 53, 68, 85),
    dark: Color32::from_rgba_unmultiplied_const(226, 232, 240, 76),
};
/// Technical viewport cues are independent of action and operational-state colors.
pub const AXES: [Color32; 3] = [
    Color32::from_rgb(227, 99, 108),
    Color32::from_rgb(117, 202, 131),
    Color32::from_rgb(107, 162, 242),
];
pub const PIVOT: Color32 = Color32::from_rgb(244, 208, 144);
/// Inset editable fields and raised chrome are intentionally separate surface roles.
pub const CONTROL_HEIGHT: f32 = 28.;
pub const COMPACT_CONTROL_HEIGHT: f32 = 28.;
pub const ACTION_PADDING: egui::Vec2 = egui::vec2(10., 4.);
pub const GAP: f32 = 4.;
pub const SECTION_GAP: f32 = 16.;
pub const FIELD_RADIUS: u8 = 4;
pub const BUTTON_RADIUS: u8 = 4;
pub const DIALOG_RADIUS: u8 = 8;
pub const CARD_RADIUS: u8 = 8;

pub fn install(ctx: &egui::Context) {
    ctx.set_style_of(egui::Theme::Light, style(egui::Theme::Light));
    ctx.set_style_of(egui::Theme::Dark, style(egui::Theme::Dark));
    ctx.set_theme(egui::ThemePreference::System);
}

pub(crate) fn configure(ctx: &egui::Context, interface: Interface) {
    let key = egui::Id::new("studio-interface");
    let previous = ctx
        .data(|d| d.get_temp::<Interface>(key))
        .unwrap_or_default();
    if previous == interface {
        return;
    }
    for appearance in [egui::Theme::Light, egui::Theme::Dark] {
        ctx.style_mut_of(appearance, |style| {
            if previous.comfortable != interface.comfortable {
                style.spacing.item_spacing = if interface.comfortable {
                    egui::vec2(8., 7.)
                } else {
                    egui::Vec2::splat(GAP)
                };
                style.spacing.interact_size.y = if interface.comfortable {
                    32.
                } else {
                    CONTROL_HEIGHT
                };
            }
            if previous.tooltips != interface.tooltips {
                let defaults = egui::style::Interaction::default();
                style.interaction.tooltip_delay = if interface.tooltips {
                    defaults.tooltip_delay
                } else {
                    f32::INFINITY
                };
                style.interaction.tooltip_grace_time = if interface.tooltips {
                    defaults.tooltip_grace_time
                } else {
                    0.
                };
            }
            if previous.reduce_motion != interface.reduce_motion {
                style.scroll_animation = if interface.reduce_motion {
                    egui::style::ScrollAnimation::none()
                } else {
                    egui::style::ScrollAnimation::default()
                };
            }
            if previous.accent != interface.accent {
                set_accent(&mut style.visuals, appearance);
            }
        });
    }
    ctx.data_mut(|d| d.insert_temp(key, interface));
}

fn interface(ctx: &egui::Context) -> Interface {
    ctx.data(|d| d.get_temp::<Interface>(egui::Id::new("studio-interface")))
        .unwrap_or_default()
}

pub(crate) fn motion_time(ctx: &egui::Context, seconds: f32) -> f32 {
    if interface(ctx).reduce_motion {
        0.
    } else {
        seconds
    }
}

pub(crate) fn tooltips(ctx: &egui::Context) -> bool {
    interface(ctx).tooltips
}

pub(crate) fn toolbar_labels(ctx: &egui::Context) -> bool {
    interface(ctx).toolbar_labels
}

fn set_accent(v: &mut egui::Visuals, appearance: egui::Theme) {
    v.hyperlink_color = ACCENT.for_theme(appearance);
    v.selection.bg_fill = SELECTED.for_theme(appearance);
    v.selection.stroke = Stroke::new(1., FOCUS.for_theme(appearance));
    v.widgets.active.bg_fill = SELECTED.for_theme(appearance);
    v.widgets.active.weak_bg_fill = SELECTED.for_theme(appearance);
    v.widgets.active.bg_stroke = Stroke::new(1., ACCENT.for_theme(appearance));
}

fn style(appearance: egui::Theme) -> egui::Style {
    let mut style = egui::Style {
        animation_time: 0.,
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(GAP, GAP);
    style.spacing.button_padding = ACTION_PADDING;
    style.spacing.interact_size.y = CONTROL_HEIGHT;
    style.spacing.text_edit_width = 120.;
    style.spacing.window_margin = egui::Margin::same(16);
    // Use the foreground color for a visible thumb on opaque and translucent surfaces.
    style.spacing.scroll.foreground_color = true;
    style.spacing.scroll.floating_width = 4.;
    style.spacing.scroll.bar_width = 8.;
    style.spacing.scroll.floating_allocated_width = 6.;
    style.spacing.scroll.dormant_handle_opacity = 0.45;
    style.spacing.scroll.active_handle_opacity = 0.65;
    style.spacing.scroll.interact_handle_opacity = 0.9;
    style.spacing.scroll.dormant_background_opacity = 0.12;
    style.spacing.scroll.active_background_opacity = 0.2;
    style.visuals = match appearance {
        egui::Theme::Dark => egui::Visuals::dark(),
        egui::Theme::Light => egui::Visuals::light(),
    };
    let v = &mut style.visuals;
    // Disabled commands dim as a whole; enabled read-only observations retain full contrast.
    v.disabled_alpha = 0.72;
    v.panel_fill = SURFACE.for_theme(appearance);
    v.window_fill = SURFACE.for_theme(appearance);
    v.extreme_bg_color = CANVAS.for_theme(appearance);
    v.text_edit_bg_color = Some(INPUT.for_theme(appearance));
    v.faint_bg_color = RAISED.for_theme(appearance);
    v.code_bg_color = CANVAS.for_theme(appearance);
    v.weak_text_color = Some(SECONDARY.for_theme(appearance));
    v.warn_fg_color = WARNING.for_theme(appearance);
    v.error_fg_color = ERROR.for_theme(appearance);
    v.window_corner_radius = CornerRadius::same(DIALOG_RADIUS);
    v.menu_corner_radius = CornerRadius::same(BUTTON_RADIUS);
    v.window_stroke = Stroke::new(1., DIVIDER.for_theme(appearance));
    for widget in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        widget.bg_fill = RAISED.for_theme(appearance);
        widget.weak_bg_fill = RAISED.for_theme(appearance);
        widget.bg_stroke = Stroke::new(1., DIVIDER.for_theme(appearance));
        widget.fg_stroke = Stroke::new(1., TEXT.for_theme(appearance));
        widget.corner_radius = CornerRadius::same(BUTTON_RADIUS);
        widget.expansion = 0.;
    }
    v.widgets.hovered.bg_fill = HOVER.for_theme(appearance);
    v.widgets.hovered.weak_bg_fill = HOVER.for_theme(appearance);
    v.widgets.hovered.bg_stroke = Stroke::new(1., BORDER.for_theme(appearance));
    set_accent(v, appearance);
    v.widgets.noninteractive.bg_fill = SURFACE.for_theme(appearance);
    v.widgets.noninteractive.weak_bg_fill = SURFACE.for_theme(appearance);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1., DIVIDER.for_theme(appearance));
    v.widgets.noninteractive.fg_stroke = Stroke::new(1., TEXT.for_theme(appearance));
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(12.));
    style
        .text_styles
        .insert(TextStyle::Heading, super::typography::semibold(14.));
    style
}

/// Form and inspection scrollers reserve a visible thumb beside their fields.
pub fn solid_scroll_style() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        foreground_color: true,
        bar_width: 6.,
        handle_min_length: 32.,
        ..egui::style::ScrollStyle::solid()
    }
}

pub fn focus(ui: &egui::Ui, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(1.),
            BUTTON_RADIUS,
            Stroke::new(1., FOCUS.color()),
            egui::StrokeKind::Outside,
        );
    }
}
pub fn focus_field(ui: &egui::Ui, rect: egui::Rect, radius: impl Into<CornerRadius>) {
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(1.25, FOCUS.color()),
        egui::StrokeKind::Inside,
    );
}

/// Readable accents for user tags, independent of operational success/warning colors.
pub const TAG_COLORS: [[u8; 3]; 12] = [
    [112, 194, 242],
    [188, 160, 245],
    [240, 159, 187],
    [238, 179, 111],
    [135, 211, 174],
    [115, 209, 211],
    [161, 186, 245],
    [220, 161, 232],
    [235, 167, 148],
    [203, 201, 128],
    [165, 213, 139],
    [134, 198, 225],
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_identity_is_distinct_and_legible_across_themes() {
        fn luminance(c: Color32) -> f32 {
            let [r, g, b, _] = egui::Rgba::from(c).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b
        }
        for dark in [false, true] {
            let resolve = |color: ThemeColor| if dark { color.dark } else { color.light };
            let mut used = std::collections::HashSet::new();
            for kind in crate::source::Kind::ALL {
                let ink = resolve(document(kind));
                assert!(used.insert(ink));
                for background in [
                    resolve(CHROME),
                    resolve(STRUCTURE),
                    resolve(PROPERTIES),
                    resolve(RAISED).lerp_to_gamma(ink, 0.09),
                    resolve(TREE_SELECTION),
                ] {
                    let a = luminance(ink);
                    let b = luminance(background);
                    assert!(
                        (a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5,
                        "{kind:?} on {background:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn unavailable_commands_look_different_while_read_only_values_stay_legible() {
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        let mut rects = [egui::Rect::NOTHING; 3];
        let mut clicked = [false; 2];
        let mut draw = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600., 300.),
                    )),
                    events,
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        ui.horizontal(|ui| {
                            let resume = ui.button("Resume test");
                            let pause = ui.add_enabled(false, egui::Button::new("Pause test"));
                            let time = ui.label("0.600 s · read only");
                            rects = [resume.rect, pause.rect, time.rect];
                            clicked = [resume.clicked(), pause.clicked()];
                        });
                    });
                },
            );
            output.textures_delta.clear();
            (output, rects, clicked)
        };
        let _ = draw(vec![]);
        let (output, rects, _) = draw(vec![]);
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        let brightest = |rect: egui::Rect| {
            primitives
                .iter()
                .filter_map(|p| {
                    let egui::epaint::Primitive::Mesh(mesh) = &p.primitive else {
                        return None;
                    };
                    mesh.vertices
                        .iter()
                        .filter(|v| rect.contains(v.pos) && p.clip_rect.contains(v.pos))
                        .map(|v| {
                            let [r, g, b, _] = v.color.to_array();
                            u32::from(r) + u32::from(g) + u32::from(b)
                        })
                        .max()
                })
                .max()
                .unwrap()
        };
        let enabled = brightest(rects[0]);
        let disabled = brightest(rects[1]);
        assert!(
            disabled * 100 < enabled * 85,
            "disabled command must be visibly distinct: {disabled} versus {enabled}"
        );
        assert_eq!(
            brightest(rects[2]),
            enabled,
            "read-only observations must retain normal contrast"
        );
        let click = |at| {
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: Default::default(),
                },
            ]
        };
        assert_eq!(draw(click(rects[1].center())).2, [false, false]);
        assert_eq!(draw(click(rects[0].center())).2, [true, false]);
    }
}
