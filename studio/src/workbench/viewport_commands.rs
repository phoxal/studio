//! Creation, placement and inspection tools for the viewport.
use super::{spatial, viewport_tools};
use crate::{
    app::Editor,
    assembly_ui,
    construction::{self, PlacementCommand, Shape},
    source::{Definition, Kind},
    ui::{
        icons::{self, Icon},
        theme, widgets,
    },
    viewport::measurement,
};
use bevy_egui::egui;

pub(crate) const TOOL_ICON_SIZE: f32 = 18.;
const TOOL_HEIGHT: f32 = 38.;
const CATEGORY_HEIGHT: f32 = 20.;
pub(super) const TOOLBAR_HEIGHT: f32 = TOOL_HEIGHT + CATEGORY_HEIGHT;
const CATEGORY_SPACING: f32 = 5.;
const TOOL_SPACING: f32 = 2.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Extrude,
    Revolve,
    Combine,
    Solid,
    Round,
    Move,
    PhysicalMaterial,
    Component,
    SceneParticipant,
    SceneFrame,
    Joint,
    Connections,
    Align,
    Measure,
    Clearance,
    Section,
    Import,
    Capability,
}

use Tool::*;

type Category = (&'static str, &'static [Tool]);

const COMPONENT_CATEGORIES: &[Category] = &[
    ("Create", &[Solid, Extrude, Revolve, Import]),
    ("Modify", &[Combine, Round, Move]),
    ("Assemble", &[Joint, Align]),
    ("Physical", &[Capability, PhysicalMaterial]),
    ("Inspect", &[Measure, Clearance, Section]),
];

const ASSEMBLY_CATEGORIES: &[Category] = &[
    ("Placement", &[Component, Move, Align, Connections]),
    ("Inspect", &[Measure, Clearance, Section]),
];

const SCENE_CATEGORIES: &[Category] = &[
    ("Scene", &[SceneParticipant, Move, SceneFrame]),
    ("Inspect", &[Measure, Clearance, Section]),
];

fn categories(editor: &Editor) -> &[Category] {
    match editor.document().as_deref() {
        Some(doc) if doc.kind() == Kind::Component && !doc.is_composite_component() => {
            COMPONENT_CATEGORIES
        }
        Some(doc) if doc.kind().is_world() => SCENE_CATEGORIES,
        _ => ASSEMBLY_CATEGORIES,
    }
}

impl Tool {
    fn presentation(self) -> (&'static str, Mark, &'static str) {
        use Mark::Icon as Glyph;
        match self {
            Extrude => (
                "Extrude",
                Mark::Extrude,
                "Give a flat profile depth in one or both directions.",
            ),
            Revolve => ("Revolve", Mark::Revolve, "Revolve profiles around an axis."),
            Combine => (
                "Combine",
                Mark::Intersect,
                "Merge, cut or intersect two Solids in this Component.",
            ),
            Solid => (
                "Solid",
                Glyph(Icon::Solid),
                "Place a box, cylinder, sphere or capsule.",
            ),
            Round => (
                "Round edges",
                Mark::Fillet,
                "Set one radius for all edges of a box.",
            ),
            Move => (
                "Move",
                Glyph(Icon::Move),
                "Change an object's position and rotation.",
            ),
            PhysicalMaterial => (
                construction::material_assignment::TITLE,
                Glyph(Icon::Material),
                "Assign a physical material to a Solid in this Component.",
            ),
            Component => (
                "Component",
                Glyph(Icon::definition(Kind::Component)),
                "Design a new Component or place an existing one.",
            ),
            SceneParticipant => (
                "Add",
                Glyph(Icon::Plus),
                "Place a System, Component, or test object.",
            ),
            SceneFrame => (
                "Frame",
                Glyph(Icon::Transform),
                "Define a named frame in the Scene.",
            ),
            Joint => (
                "Joint",
                Glyph(Icon::Connect),
                "Use two selected local Solids or pick two surfaces. Shortcut: C.",
            ),
            Connections => (
                "Connections",
                Glyph(Icon::Connect),
                "Connect bodies at their current positions or align surfaces. Select a connection to detach it.",
            ),
            Align => ("Align", Mark::Align, "Align parts to a reference or plane."),
            Measure => (
                "Measure",
                Mark::Ruler,
                "Measure the distance between two points on surfaces.",
            ),
            Clearance => (
                "Clearance",
                Glyph(Icon::Clearance),
                "Check the distance or interference between two collision shapes.",
            ),
            Section => (
                "Section Analysis",
                Glyph(Icon::Section),
                "Inspect the inside of this definition with a movable cutting plane.",
            ),
            Import => (
                "Import GLB…",
                Glyph(Icon::Folder),
                "Choose a GLB mesh and check its units and orientation.",
            ),
            Capability => (
                "Capability",
                Glyph(Icon::Hardware),
                "Add a physical capability to the active integrated Component.",
            ),
        }
    }

    fn command(self) -> Option<PlacementCommand> {
        Some(match self {
            Move => PlacementCommand::Move,
            _ => return None,
        })
    }

    fn shape(self) -> Option<Shape> {
        Some(match self {
            Self::Extrude => Shape::Extrude,
            Self::Revolve => Shape::Revolve,
            Self::Combine => Shape::Combine,
            Self::Round => Shape::Round,
            _ => return None,
        })
    }

    fn visible(self, editor: &Editor, integrated: bool) -> bool {
        match self {
            Extrude | Revolve | Solid | Combine | Round | Joint | Import | Capability
            | PhysicalMaterial => integrated,
            Component => editor
                .document()
                .is_some_and(|doc| !doc.kind().is_world() && doc.can_include_components()),
            SceneParticipant => super::scene::active(editor),
            SceneFrame => editor
                .document()
                .is_some_and(|doc| doc.kind() == Kind::Scene),
            Connections => !integrated && !super::scene::active(editor) && self.available(editor),
            Align => !super::scene::active(editor),
            Clearance => measurement::clearance_available(editor),
            Move | Measure | Section => true,
        }
    }

    fn available(self, editor: &Editor) -> bool {
        let authoring = viewport_tools::authoring(editor) && editor.editable();
        let editing = editor.navigation_has_edit();
        match self {
            Measure => !editing && measurement::available(editor),
            Clearance => !editing && measurement::clearance_available(editor),
            Section => !editing && crate::viewport::section::available(editor),
            _ if !authoring => false,
            _ if self.command().is_some() => {
                !editing
                    && (editor.viewport_command_active()
                        || construction::placement_command_available(
                            editor,
                            self.command().unwrap(),
                        ))
            }
            _ if editing => false,
            Solid | Import => true,
            PhysicalMaterial => construction::material_assignment::has_solids(editor),
            SceneParticipant | SceneFrame => !crate::scene_ui::has_draft(editor),
            Joint => spatial::connect_targets_available(editor),
            Connections => {
                selected_attachment(editor).is_some()
                    || assembly_ui::can_attach_at_current_positions(editor)
            }

            Align => {
                editor.viewport_command_active()
                    || construction::placement_command_available(
                        editor,
                        PlacementCommand::AlignPlane,
                    )
            }
            _ => true,
        }
    }

    fn is_menu(self) -> bool {
        matches!(
            self,
            Solid | Component | SceneParticipant | Connections | Align | Capability
        )
    }

    fn menu(self, ui: &mut egui::Ui, editor: &mut Editor) {
        use widgets::submenu;
        match self {
            Solid => construction::primitive_menu(ui, editor),
            Component => super::system::composition_menu(ui, editor),
            SceneParticipant => super::scene::system_add(ui, editor),
            Connections => {
                if let Some(id) = selected_attachment(editor)
                    && submenu::command(
                        ui,
                        Icon::Close,
                        "Disconnect",
                        "",
                        true,
                        "Keep both parts in place and remove this connection.",
                    )
                    && let Err(error) = assembly_ui::remove(editor, id)
                {
                    editor.fail(error);
                }
                assembly_ui::connections_menu(ui, editor);
            }
            Align => spatial::alignment_menu(ui, editor),
            Capability => {
                let selected = editor.selected().cloned().filter(|id| {
                    editor.document().is_some_and(|doc| {
                        matches!(doc.definition(), Definition::Assembly(model)
                            if model.solids.iter().any(|solid| &solid.id == id))
                    })
                });
                crate::integration_ui::add_feature_menu(ui, editor, selected.as_ref());
            }
            _ => unreachable!("only tools with a menu can open a submenu"),
        }
    }

    fn availability(self, editor: &Editor, help: &'static str) -> (bool, &'static str) {
        if let Some(reason) = self
            .command()
            .and_then(|command| construction::placement_prerequisite(editor, command))
        {
            return (false, reason);
        }
        if let Some(shape) = self.shape()
            && let Some(reason) = construction::shape_prerequisite(editor, shape)
        {
            return (false, reason);
        }
        (self.available(editor), help)
    }

    fn activate(self, editor: &mut Editor) {
        if let Some(command) = self.command() {
            construction::begin_placement_command(editor, command);
        } else if let Some(shape) = self.shape() {
            construction::begin_shape(editor, shape);
        } else {
            match self {
                Import => construction::begin_import(editor),
                PhysicalMaterial => construction::material_assignment::begin(editor),
                Joint => construction::begin_connect(editor),
                Measure => measurement::begin(editor),
                Clearance => measurement::begin_clearance(editor),
                Section => crate::viewport::section::begin(editor),
                SceneFrame => super::scene::open_frame(editor),
                _ => unreachable!("only direct tools can be activated"),
            }
        }
    }

    fn dropdown(self, ui: &mut egui::Ui, editor: &mut Editor) {
        let (label, mark, help) = self.presentation();
        let (available, help) = self.availability(editor, help);
        if self.is_menu() && available {
            widgets::submenu::branch_with_glyph(
                ui,
                label,
                "",
                help,
                |painter, center, color| mark.paint_sized(painter, center, color, 16.),
                |ui| self.menu(ui, editor),
            );
        } else if widgets::submenu::command_with_glyph(
            ui,
            label,
            if self == Joint { "C" } else { "" },
            available,
            help,
            |painter, center, color| mark.paint_sized(painter, center, color, 16.),
        ) {
            editor.cancel_viewport_command();
            self.activate(editor);
        }
    }
}

fn selected_attachment(editor: &Editor) -> Option<phoxal::model::identity::ObjectId> {
    let selected = editor.selected()?;
    let document = editor.document()?;
    document
        .definition()
        .integration()?
        .attachments
        .iter()
        .find(|link| &link.id == selected)
        .map(|link| link.id.clone())
}

struct ToolbarGroup {
    label: &'static str,
    caption_width: f32,
    tools: Vec<(Tool, f32)>,
    visible: usize,
}

impl ToolbarGroup {
    fn tools_width(&self, count: usize) -> f32 {
        self.tools[..count]
            .iter()
            .map(|(_, width)| width)
            .sum::<f32>()
            + TOOL_SPACING * count.saturating_sub(1) as f32
    }

    fn width(&self, count: usize) -> f32 {
        let caption_padding = if count < self.tools.len() { 22. } else { 10. };
        self.tools_width(count)
            .max(self.caption_width + caption_padding)
    }
}

/// Move commands into overflow in a fixed order as the available width shrinks.
fn fit_groups(groups: &mut [ToolbarGroup], available: f32) -> bool {
    let mut width = CATEGORY_SPACING * groups.len().saturating_sub(1) as f32;
    for group in groups.iter_mut() {
        group.visible = group.tools.len();
        width += group.width(group.visible);
    }
    if width <= available {
        return true;
    }

    // Keep at least one command in each group for as long as space permits.
    let longest_group = groups
        .iter()
        .map(|group| group.tools.len())
        .max()
        .unwrap_or(0);
    for count in (1..=longest_group).rev() {
        for group in groups.iter_mut().rev() {
            if group.visible == count {
                let previous_width = group.width(count);
                group.visible -= 1;
                width += group.width(group.visible) - previous_width;
                if width <= available {
                    return true;
                }
            }
        }
    }
    false
}

fn tool_width(ui: &egui::Ui, label: &str, menu: bool) -> f32 {
    if !theme::toolbar_labels(ui.ctx()) {
        return if menu { 42. } else { 34. };
    }
    (command_text(ui, label, theme::TEXT.color()).size().x + if menu { 22. } else { 10. }).max(43.)
}

pub(crate) fn tool_mark(command: &str) -> Mark {
    COMPONENT_CATEGORIES
        .iter()
        .chain(ASSEMBLY_CATEGORIES)
        .chain(SCENE_CATEGORIES)
        .flat_map(|(_, tools)| tools.iter())
        .find_map(|tool| {
            let (label, mark, _) = tool.presentation();
            (label == command).then_some(mark)
        })
        .unwrap_or(Mark::Icon(Icon::Solid))
}

pub(super) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor, tool_active: bool) {
    let integrated = editor
        .document()
        .is_some_and(|doc| doc.kind() == Kind::Component && !doc.is_composite_component());
    let mut groups: Vec<_> = categories(editor)
        .iter()
        .filter_map(|(label, tools)| {
            let tools: Vec<_> = tools
                .iter()
                .copied()
                .filter(|tool| tool.visible(editor, integrated))
                .map(|tool| (tool, tool_width(ui, tool.presentation().0, tool.is_menu())))
                .collect();
            (!tools.is_empty()).then(|| ToolbarGroup {
                label,
                caption_width: command_text(ui, label, theme::TEXT.color()).size().x,
                tools,
                visible: 0,
            })
        })
        .collect();
    if !fit_groups(&mut groups, ui.available_width()) {
        let button = widgets::button::toolbar_icon(
            ui,
            Icon::More,
            "More viewport tools",
            "Show the tools that do not fit in the toolbar.",
            None,
            true,
        );
        if button.clicked() {
            editor.cancel_viewport_command();
        }
        widgets::submenu::popup(&button, |ui| {
            for group in &groups {
                widgets::submenu::section(ui, group.label);
                for &(tool, _) in &group.tools {
                    tool.dropdown(ui, editor);
                }
            }
        });
        return;
    }

    let active_feature = tool_active
        .then(|| construction::active_tool_title(editor))
        .flatten();
    ui.spacing_mut().item_spacing.x = CATEGORY_SPACING;
    for (index, group) in groups.iter().enumerate() {
        let label = group.label;
        let size = egui::vec2(group.width(group.visible), TOOLBAR_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        if index > 0 {
            ui.painter().vline(
                rect.left() - CATEGORY_SPACING * 0.5,
                (rect.top() + 6.)..=(rect.bottom() - 6.),
                egui::Stroke::new(1., theme::DIVIDER.color()),
            );
        }
        let tools_rect = rect.with_max_y(rect.top() + TOOL_HEIGHT);
        let category_rect = rect.with_min_y(tools_rect.bottom());
        let mut tools_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt((label, "tools"))
                .max_rect(tools_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        tools_ui.spacing_mut().item_spacing.x = TOOL_SPACING;
        let inset = (size.x - group.tools_width(group.visible)) / 2.;
        if inset > TOOL_SPACING {
            tools_ui.add_space(inset - TOOL_SPACING);
        }
        for &(tool, _) in &group.tools[..group.visible] {
            let (label, mark, help) = tool.presentation();
            let active = active_feature == Some(label)
                || tool
                    .command()
                    .is_some_and(|command| construction::placement_target_is(editor, command));
            let (available, help) = tool.availability(editor, help);
            let response = labeled_tool(
                &mut tools_ui,
                label,
                help,
                available || active,
                active.then_some(true),
                tool.is_menu(),
                |painter, center, color| mark.paint_sized(painter, center, color, TOOL_ICON_SIZE),
            );
            if response.clicked() {
                editor.cancel_viewport_command();
                if active {
                    continue;
                }
            }
            if tool.is_menu() {
                widgets::submenu::popup(&response, |ui| tool.menu(ui, editor));
            } else if available && response.clicked() {
                tool.activate(editor);
            }
        }

        let mut category_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt((label, "category"))
                .max_rect(category_rect)
                .layout(egui::Layout::top_down(egui::Align::Center)),
        );
        category_ui.spacing_mut().interact_size.y = CATEGORY_HEIGHT;
        category_ui.spacing_mut().button_padding.y = 0.;
        let text = command_text(&category_ui, label, theme::SECONDARY.color());
        let overflow = &group.tools[group.visible..];
        if overflow.is_empty() {
            let response = category_ui.interact(
                category_rect,
                category_ui.id().with("label"),
                egui::Sense::hover(),
            );
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, label));
            category_ui.painter().galley(
                category_rect.center() - text.size() / 2.,
                text,
                theme::SECONDARY.color(),
            );
        } else {
            let button = widgets::button::toolbar_glyph(
                &mut category_ui,
                label,
                &format!("Open more {label} tools."),
                None,
                true,
                egui::vec2(size.x, CATEGORY_HEIGHT),
                |painter, center, color| {
                    let text_size = text.size();
                    let origin = center - egui::vec2(text_size.x / 2. + 5., text_size.y / 2.);
                    painter.galley_with_override_text_color(origin, text, color);
                    chevron(
                        painter,
                        center + egui::vec2(text_size.x / 2. + 3., 0.),
                        color,
                    );
                },
            );
            if button.clicked() {
                editor.cancel_viewport_command();
            }
            widgets::submenu::popup(&button, |ui| {
                for &(tool, _) in overflow {
                    tool.dropdown(ui, editor);
                }
            });
        }
    }
}

fn labeled_tool(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    enabled: bool,
    selected: Option<bool>,
    menu: bool,
    glyph: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) -> egui::Response {
    let text = command_text(ui, label, theme::TEXT.color());
    let width = tool_width(ui, label, menu);
    let show_label = theme::toolbar_labels(ui.ctx());
    let label_size = text.size();
    let gap = 2.;
    widgets::button::toolbar_glyph(
        ui,
        label,
        help,
        selected,
        enabled,
        egui::vec2(width, TOOL_HEIGHT),
        |painter, center, color| {
            if !show_label {
                glyph(
                    painter,
                    center - egui::vec2(if menu { 3. } else { 0. }, 0.),
                    color,
                );
                if menu {
                    chevron(painter, center + egui::vec2(14., 0.), color);
                }
                return;
            }
            let top = center.y - (TOOL_ICON_SIZE + gap + label_size.y) / 2.;
            glyph(
                painter,
                egui::pos2(center.x, top + TOOL_ICON_SIZE / 2.),
                color,
            );
            let origin = egui::pos2(
                center.x - label_size.x / 2. - if menu { 5. } else { 0. },
                top + TOOL_ICON_SIZE + gap,
            );
            painter.galley_with_override_text_color(origin, text, color);
            if menu {
                chevron(
                    painter,
                    origin + egui::vec2(label_size.x + 7., label_size.y / 2.),
                    color,
                );
            }
        },
    )
}

fn chevron(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
    painter.add(egui::Shape::line(
        [
            egui::vec2(-3., -1.5),
            egui::vec2(0., 1.5),
            egui::vec2(3., -1.5),
        ]
        .map(|offset| center + offset)
        .to_vec(),
        egui::Stroke::new(1.2, color),
    ));
}

fn command_text(ui: &egui::Ui, label: &str, color: egui::Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter()
        .layout_no_wrap(label.into(), egui::FontId::proportional(12.), color)
}

#[derive(Clone, Copy)]
pub(crate) enum Mark {
    Icon(Icon),
    Extrude,
    Revolve,
    Fillet,
    Align,
    Ruler,
    Intersect,
}

impl Mark {
    pub(crate) fn paint_sized(
        self,
        painter: &egui::Painter,
        center: egui::Pos2,
        color: egui::Color32,
        size: f32,
    ) {
        let scale = size / 22.;
        let stroke = egui::Stroke::new(size / 12., color);
        let point = |x, y| center + egui::vec2(x, y) * scale;
        let line = |a: (f32, f32), b: (f32, f32)| {
            painter.line_segment([point(a.0, a.1), point(b.0, b.1)], stroke);
        };
        let path = |vertices: &[(f32, f32)]| {
            painter.add(egui::Shape::line(
                vertices.iter().map(|&(x, y)| point(x, y)).collect(),
                stroke,
            ));
        };
        match self {
            Self::Icon(icon) => icons::paint_sized(painter, center, icon, color, size),
            Self::Intersect => {
                path(&[(-10., 4.), (-2., -2.), (10., -2.), (2., 4.), (-10., 4.)]);
                path(&[(-4., -8.), (4., -8.), (4., 8.), (-4., 8.), (-4., -8.)]);
                line((-4., 1.), (4., -1.));
            }
            Self::Extrude => {
                path(&[(-9., 3.), (-9., 8.), (9., 8.), (9., 3.)]);
                line((0., 4.), (0., -9.));
                path(&[(-4., -5.), (0., -9.), (4., -5.)]);
            }
            Self::Revolve => {
                line((0., -10.), (0., 10.));
                path(&[(0., -6.), (6., -6.), (6., 1.), (0., 1.)]);
                path(&[
                    (-6., -3.),
                    (-9., 0.),
                    (-8., 4.),
                    (-3., 7.),
                    (4., 7.),
                    (9., 4.),
                    (9., 1.),
                ]);
                path(&[(5., 3.), (9., 0.), (11., 4.)]);
            }
            Self::Fillet => {
                line((-8., -8.), (-8., 2.));
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [
                        point(-8., 2.),
                        point(-8., 6.),
                        point(-6., 8.),
                        point(-2., 8.),
                    ],
                    false,
                    egui::Color32::TRANSPARENT,
                    stroke,
                ));
                line((-2., 8.), (9., 8.));
            }
            Self::Align => {
                line((-9., -7.), (9., -7.));
                line((-5., 0.), (5., 0.));
                line((-8., 7.), (8., 7.));
            }
            Self::Ruler => {
                path(&[(-10., -5.), (-5., -10.), (10., 5.), (5., 10.), (-10., -5.)]);
                for x in [-2., 2., 6.] {
                    line((x, x - 5.), (x - 2.8, x - 2.2));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_overflow_adds_only_the_commands_that_stop_fitting() {
        let groups = || {
            [
                ToolbarGroup {
                    label: "Scene",
                    caption_width: 36.,
                    tools: vec![(SceneParticipant, 55.), (Move, 58.), (SceneFrame, 67.)],
                    visible: 0,
                },
                ToolbarGroup {
                    label: "Inspect",
                    caption_width: 39.,
                    tools: vec![(Measure, 67.)],
                    visible: 0,
                },
            ]
        };
        for (width, counts) in [
            (256., [3, 1]),
            (255., [2, 1]),
            (187., [2, 1]),
            (186., [1, 1]),
            (160., [1, 1]),
            (130., [1, 1]),
            (129., [1, 0]),
            (124., [1, 0]),
        ] {
            let mut groups = groups();
            assert!(fit_groups(&mut groups, width));
            assert_eq!(groups.map(|group| group.visible), counts);
        }
        assert!(!fit_groups(&mut groups(), 123.));
    }

    #[test]
    fn empty_component_offers_simple_profiles_but_needs_solids_to_combine() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("component.xml");
        std::fs::write(
            &file,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Chassis"/>"#,
        )
        .unwrap();
        let editor = Editor::testing(crate::documents::DocumentSession::open(file).unwrap());
        for tool in [Solid, Extrude, Revolve, Import, Round, Combine] {
            let (available, why) = tool.availability(&editor, tool.presentation().2);
            assert_eq!(
                available,
                matches!(tool, Solid | Extrude | Revolve | Import),
                "{why}"
            );
        }
    }
}
