//! Contextual CAD commands for the active Design workspace.
use super::{spatial, viewport_tools};
use crate::{
    app::Editor,
    assembly_ui,
    construction::{self, CadCommand, sketch},
    source::{Definition, Kind},
    ui::{
        icons::{self, Icon},
        theme, widgets,
    },
    viewport::measurement,
};
use bevy_egui::egui;

pub(crate) const CAD_ICON_SIZE: f32 = 18.;
const TOOL_HEIGHT: f32 = 38.;
const CATEGORY_HEIGHT: f32 = 20.;
pub(super) const TOOLBAR_HEIGHT: f32 = TOOL_HEIGHT + CATEGORY_HEIGHT;
const CATEGORY_SPACING: f32 = 5.;
const TOOL_SPACING: f32 = 2.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Sketch,
    Extrude,
    Revolve,
    Hole,
    Solid,
    Pattern,
    Mirror,
    Fillet,
    Chamfer,
    Shell,
    Move,
    PhysicalMaterial,
    Component,
    SceneParticipant,
    SceneFrame,
    Joint,
    Connections,
    Align,
    Mount,
    Measure,
    Clearance,
    Section,
    Import,
    Capability,
}

use Tool::*;

type Category = (&'static str, &'static [Tool]);

const COMPONENT_CATEGORIES: &[Category] = &[
    ("Create", &[Solid, Sketch, Extrude, Revolve, Import]),
    (
        "Modify",
        &[Hole, Fillet, Chamfer, Shell, Pattern, Mirror, Move],
    ),
    ("Assemble", &[Joint, Mount, Align]),
    ("Physical", &[Capability, PhysicalMaterial]),
    ("Inspect", &[Measure, Clearance, Section]),
];

const ASSEMBLY_CATEGORIES: &[Category] = &[
    ("Placement", &[Component, Move, Align, Mount, Connections]),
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
            Sketch => (
                "Sketch",
                Glyph(Icon::Sketch),
                "Draw on an origin plane or a planar face, or edit the selected Sketch.",
            ),
            Extrude => (
                "Extrude",
                Mark::Extrude,
                "Extrude profiles to create, join, cut, or intersect a Solid.",
            ),
            Revolve => ("Revolve", Mark::Revolve, "Revolve profiles around an axis."),
            Hole => (
                "Hole",
                Mark::Ring,
                "Place and preview a hole on a flat face.",
            ),
            Solid => (
                "Solid",
                Glyph(Icon::Solid),
                "Place a box, sphere or cylinder.",
            ),
            Pattern => (
                "Pattern",
                Glyph(Icon::Grid),
                "Create a linear or circular pattern of an existing feature.",
            ),
            Mirror => (
                "Mirror",
                Mark::Mirror,
                "Reflect an existing feature across a plane.",
            ),
            Fillet => ("Fillet", Mark::Fillet, "Round edges on a CAD Solid."),
            Chamfer => ("Chamfer", Mark::Chamfer, "Bevel edges on a CAD Solid."),
            Shell => (
                "Shell",
                Mark::Shell,
                "Hollow a CAD Solid with optional openings.",
            ),
            Move => (
                "Move",
                Glyph(Icon::Move),
                "Change an object's position and rotation.",
            ),
            PhysicalMaterial => (
                construction::material_assignment::TITLE,
                Glyph(Icon::Solid),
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
                "Connect loose parts using bodies, surfaces or Mounts, or disconnect a selected link.",
            ),
            Align => ("Align", Mark::Align, "Align parts to a reference or plane."),
            Mount => (
                "Mount",
                Glyph(Icon::Focus),
                "Define a named mounting frame on a Solid.",
            ),
            Measure => (
                "Measure",
                Mark::Ruler,
                "Measure the distance between two points on surfaces.",
            ),
            Clearance => (
                "Clearance",
                Glyph(Icon::Clearance),
                "Pick two Solids to measure minimum clearance, contact, or interference from exact geometry.",
            ),
            Section => (
                "Section Analysis",
                Glyph(Icon::Clearance),
                "Inspect the inside of this definition with a movable cutting plane.",
            ),
            Import => (
                "Import Geometry…",
                Glyph(Icon::Folder),
                "Import a GLB mesh, a single STEP body for CAD, or a STEP assembly as rigid geometry.",
            ),
            Capability => (
                "Capability",
                Glyph(Icon::Hardware),
                "Add a physical capability to the active integrated Component.",
            ),
        }
    }

    fn command(self) -> Option<CadCommand> {
        Some(match self {
            Hole => CadCommand::Hole,
            Fillet => CadCommand::Fillet,
            Chamfer => CadCommand::Chamfer,
            Shell => CadCommand::Shell,
            Pattern => CadCommand::Pattern,
            Mirror => CadCommand::Mirror,
            Move => CadCommand::Move,
            _ => return None,
        })
    }

    fn sweep(self) -> Option<sketch::SweepKind> {
        match self {
            Extrude => Some(sketch::SweepKind::Extrusion),
            Revolve => Some(sketch::SweepKind::Revolution),
            _ => None,
        }
    }

    fn visible(self, editor: &Editor, integrated: bool) -> bool {
        match self {
            Sketch | Extrude | Revolve | Hole | Solid | Pattern | Mirror | Fillet | Chamfer
            | Shell | Joint | Import | Capability | PhysicalMaterial => integrated,
            Mount => editor
                .document()
                .is_some_and(|doc| doc.kind() == Kind::Component),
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
                        || construction::cad_command_available(editor, self.command().unwrap()))
            }
            _ if editing => false,
            Sketch | Solid | Import => true,
            PhysicalMaterial => construction::material_assignment::has_solids(editor),
            SceneParticipant | SceneFrame => !crate::scene_ui::has_draft(editor),
            Joint => spatial::connect_targets_available(editor),
            Connections => {
                selected_attachment(editor).is_some()
                    || assembly_ui::can_connect_mounts(editor)
                    || assembly_ui::can_attach_at_current_positions(editor)
            }

            Align => {
                editor.viewport_command_active()
                    || construction::cad_command_available(editor, CadCommand::AlignPlane)
            }
            Mount => editor
                .graph
                .as_ref()
                .is_some_and(|graph| !graph.bodies.is_empty()),
            _ => true,
        }
    }

    fn is_menu(self) -> bool {
        matches!(
            self,
            Solid | Component | SceneParticipant | Connections | Align | Mount | Capability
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
            Mount => assembly_ui::mount::add_menu(ui, editor),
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

    fn availability(
        self,
        editor: &Editor,
        sketch_active: bool,
        help: &'static str,
    ) -> (bool, &'static str) {
        if !sketch_active
            && let Some(reason) = self
                .command()
                .and_then(|command| construction::cad_prerequisite(editor, command))
        {
            return (false, reason);
        }
        (self.available_in(editor, sketch_active), help)
    }

    fn available_in(self, editor: &Editor, sketch_active: bool) -> bool {
        if sketch_active {
            self.sweep().is_some() && sketch::can_finish_into_sweep(editor)
        } else {
            self.available(editor)
        }
    }

    fn activate(self, editor: &mut Editor) {
        if let Some(command) = self.command() {
            construction::begin_cad_command(editor, command);
        } else if let Some(kind) = self.sweep() {
            if sketch::drawing_active(editor) {
                sketch::finish_into_sweep(editor, kind);
            } else {
                construction::begin_sketch_sweep(editor, kind);
            }
        } else {
            match self {
                Sketch => {
                    let existing = editor
                        .selected()
                        .filter(|id| {
                            editor.document().is_some_and(|doc| {
                                matches!(doc.definition(), Definition::Assembly(component)
                                if component.sketches.iter().any(|sketch| &sketch.id == *id))
                            })
                        })
                        .cloned();
                    if let Some(id) = existing {
                        construction::open_sketch(editor, &id);
                    } else {
                        construction::begin_sketch(editor);
                    }
                }
                Import => construction::begin_import(editor),
                PhysicalMaterial => construction::material_assignment::begin(editor),
                Joint => construction::begin_connect(editor),
                Measure => measurement::begin(editor),
                Clearance => measurement::begin_clearance(editor),
                Section => crate::viewport::section::begin(editor),
                SceneFrame => super::scene::open_frame(editor),
                _ => unreachable!("only direct CAD tools can be activated"),
            }
        }
    }

    fn dropdown(self, ui: &mut egui::Ui, editor: &mut Editor, sketch_active: bool) {
        let (label, mark, help) = self.presentation();
        let (available, help) = self.availability(editor, sketch_active, help);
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
            if !sketch_active {
                editor.cancel_viewport_command();
            }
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

pub(crate) fn feature_mark(command: &str) -> Mark {
    if command == "CAD Parameters" {
        return Mark::Icon(Icon::FileCode);
    }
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

pub(super) fn toolbar(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    sketch_active: bool,
    feature_active: bool,
) {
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
        if button.clicked() && !sketch_active {
            editor.cancel_viewport_command();
        }
        widgets::submenu::popup(&button, |ui| {
            for group in &groups {
                widgets::submenu::section(ui, group.label);
                for &(tool, _) in &group.tools {
                    tool.dropdown(ui, editor, sketch_active);
                }
            }
        });
        return;
    }

    let can_continue_sketch = sketch_active && sketch::can_finish_into_sweep(editor);
    let active_feature = feature_active
        .then(|| construction::active_feature_title(editor))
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
        let enabled = !sketch_active || (label == "Create" && can_continue_sketch);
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
            let active = sketch_active && tool == Sketch
                || active_feature == Some(label)
                || tool
                    .command()
                    .is_some_and(|command| construction::cad_target_is(editor, command));
            let (available, help) = tool.availability(editor, sketch_active, help);
            let response = labeled_tool(
                &mut tools_ui,
                label,
                help,
                available || active,
                active.then_some(true),
                tool.is_menu(),
                |painter, center, color| mark.paint_sized(painter, center, color, CAD_ICON_SIZE),
            );
            if response.clicked() && !sketch_active {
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
                enabled,
                egui::vec2(size.x, CATEGORY_HEIGHT),
                |painter, center, color| {
                    let text_size = text.size();
                    let origin = center - egui::vec2(text_size.x / 2. + 5., text_size.y / 2.);
                    let color = if enabled {
                        color
                    } else {
                        theme::SECONDARY.color()
                    };
                    painter.galley_with_override_text_color(origin, text, color);
                    chevron(
                        painter,
                        center + egui::vec2(text_size.x / 2. + 3., 0.),
                        color,
                    );
                },
            );
            if button.clicked() && !sketch_active {
                editor.cancel_viewport_command();
            }
            widgets::submenu::popup(&button, |ui| {
                for &(tool, _) in overflow {
                    tool.dropdown(ui, editor, sketch_active);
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
            let top = center.y - (CAD_ICON_SIZE + gap + label_size.y) / 2.;
            glyph(
                painter,
                egui::pos2(center.x, top + CAD_ICON_SIZE / 2.),
                color,
            );
            let origin = egui::pos2(
                center.x - label_size.x / 2. - if menu { 5. } else { 0. },
                top + CAD_ICON_SIZE + gap,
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

pub(crate) fn sketch_tool(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    enabled: bool,
    selected: Option<bool>,
    menu: bool,
    glyph: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) -> egui::Response {
    labeled_tool(ui, label, help, enabled, selected, menu, glyph)
}

#[derive(Clone, Copy)]
pub(crate) enum Mark {
    Icon(Icon),
    Extrude,
    Revolve,
    Ring,
    Fillet,
    Chamfer,
    Shell,
    Mirror,
    Align,
    Ruler,
    ProjectFace,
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
            Self::ProjectFace => {
                path(&[(-10., 4.), (-2., 0.), (10., 0.), (2., 4.), (-10., 4.)]);
                path(&[(-10., 9.), (-2., 5.), (10., 5.), (2., 9.), (-10., 9.)]);
                line((0., -10.), (0., -1.));
                path(&[(-3., -4.), (0., -1.), (3., -4.)]);
            }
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
            Self::Ring => {
                painter.circle_stroke(center, 9.1 * scale, stroke);
                painter.circle_stroke(center, 5.9 * scale, stroke);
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
            Self::Chamfer => path(&[(-8., -8.), (-8., 2.), (-2., 8.), (9., 8.)]),
            Self::Shell => {
                path(&[(-10., -4.), (0., -9.), (10., -4.), (0., 1.), (-10., -4.)]);
                path(&[(-10., -4.), (-10., 4.), (0., 9.), (10., 4.), (10., -4.)]);
                path(&[(-5., -4.), (0., -6.5), (5., -4.), (0., -1.5), (-5., -4.)]);
                line((0., 1.), (0., 9.));
            }
            Self::Mirror => {
                path(&[(-5., -8.), (-10., -8.), (-10., 8.), (-5., 8.)]);
                path(&[(5., -8.), (10., -8.), (10., 8.), (5., 8.)]);
                for y in [-9., -3., 3.] {
                    line((0., y), (0., y + 3.));
                }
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
    use crate::{documents::DocumentSession, ui_qualification as ui};
    use phoxal::model::identity::ObjectId;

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
    fn primitive_only_components_explain_unavailable_cad_tools_before_opening_a_task() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(&source,r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um"><solid id="body" geometry="box" size="0.1 0.1 0.1"/><primary body="body"/></component>"#).unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        for tool in [Fillet, Chamfer, Hole, Shell, Pattern, Mirror] {
            let (enabled, reason) = tool.availability(&editor, false, "");
            assert!(!enabled && !reason.is_empty());
            construction::begin_cad_command(&mut editor, tool.command().unwrap());
            assert!(!construction::picking_cad_target(&editor));
        }
    }

    #[test]
    fn compact_solid_tools_keep_one_row_and_open_the_same_pattern_task() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("component.xml");
        std::fs::write(
            &source,
            r#"<component schema="1" uid="uid://mmjljon26etxb7l5y4yhc2n7um" name="Plate">
  <solid id="plate" geometry="cad"><cad>
    <box id="stock" size="0.080 0.060 0.012"/>
    <hole id="pilot" center="-0.020 0.012" diameter="0.005" side="+Z" depth="through"/>
  </cad></solid>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(DocumentSession::open(source).unwrap());
        let original = editor.document().unwrap().digest();
        let ctx = ui::context();
        let compact = egui::vec2(1024., 640.);
        let wide = egui::vec2(2200., 800.);
        let draw = |editor: &mut Editor, size| {
            ui::frame_size(&ctx, editor, vec![], size);
            ui::frame_size(&ctx, editor, vec![], size)
        };
        let click = |editor: &mut Editor, size, pos| {
            ui::frame_size(&ctx, editor, vec![egui::Event::PointerMoved(pos)], size);
            for pressed in [true, false] {
                ui::frame_size(
                    &ctx,
                    editor,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    size,
                );
            }
        };
        let controls = draw(&mut editor, wide);
        let row = controls["Create"].y;
        assert!(controls["Search"].y < row);
        assert!(controls["Solid"].x < controls["Sketch"].x);
        for &(label, _) in COMPONENT_CATEGORIES {
            assert!((controls[label].y - row).abs() <= 1.);
            assert!(controls[label].x < wide.x);
        }
        for label in [
            "Revolve",
            "Import Geometry…",
            "Chamfer",
            "Shell",
            "Pattern",
            "Mirror",
        ] {
            assert!(controls[label].y < row, "{label}");
        }
        click(&mut editor, wide, controls["Create"]);
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "a full group has a plain caption"
        );

        let controls = draw(&mut editor, compact);
        assert!(controls["View"].y > editor.canvas.center().y);
        assert!(!controls.contains_key("Pattern"), "{controls:?}");
        click(&mut editor, compact, controls["Modify"]);
        let menu = draw(&mut editor, compact);
        assert!(egui::Popup::is_any_open(&ctx));
        for label in [
            "Hole", "Fillet", "Chamfer", "Shell", "Pattern", "Mirror", "Move",
        ] {
            if let Some(position) = controls.get(label) {
                assert_eq!(menu[label], *position, "{label} stays in the toolbar");
            } else {
                assert!(
                    menu[label].y > controls["Modify"].y,
                    "{label} appears in the menu"
                );
            }
        }
        let expanded = draw(&mut editor, wide);
        assert!(!egui::Popup::is_any_open(&ctx));
        assert!(expanded["Pattern"].y < expanded["Modify"].y);

        let controls = draw(&mut editor, compact);
        click(&mut editor, compact, controls["Modify"]);
        let menu = draw(&mut editor, compact);
        click(&mut editor, compact, menu["Pattern"]);
        assert!(construction::picking_cad_target(&editor));
        let task = draw(&mut editor, compact);
        click(&mut editor, compact, task["Cancel"]);
        assert!(!construction::picking_cad_target(&editor));
        assert_eq!(editor.document().unwrap().digest(), original);

        editor.select(ObjectId::new("plate").unwrap());
        let controls = draw(&mut editor, compact);
        click(&mut editor, compact, controls["Modify"]);
        let menu = draw(&mut editor, compact);
        click(&mut editor, compact, menu["Pattern"]);
        let task = draw(&mut editor, compact);
        assert!(task.contains_key("Add Pattern"));
        assert!(!construction::picking_cad_target(&editor));
        assert!(editor.canvas.width() > 300.);
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}
