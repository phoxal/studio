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
    LibraryPart,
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
    (
        "Placement",
        &[Component, LibraryPart, Move, Align, Connections],
    ),
    ("Inspect", &[Measure, Clearance, Section]),
];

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
            LibraryPart => (
                "Add from Library…",
                Glyph(Icon::Plus),
                "Choose a motor, camera or other part to fit to the robot.",
            ),
            Component => (
                "Component",
                Glyph(Icon::definition(Kind::Component)),
                "Design a new Component or place an existing one.",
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
            Component | LibraryPart => {
                (self == LibraryPart) == editor.editing_in_room()
                    && editor
                        .document()
                        .is_some_and(|doc| !doc.kind().is_world() && doc.can_include_components())
            }
            Connections => !integrated && self.available(editor),
            Clearance => measurement::clearance_available(editor),
            Move | Measure | Section | Align => true,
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
        matches!(self, Solid | Component | Connections | Align | Capability)
    }

    fn menu(self, ui: &mut egui::Ui, editor: &mut Editor) {
        use widgets::submenu;
        match self {
            Solid => construction::primitive_menu(ui, editor),
            Component => super::system::composition_menu(ui, editor),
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
                LibraryPart => {
                    crate::library_ui::open(editor, crate::library_ui::Mode::AddComponent)
                }
                Import => construction::begin_import(editor),
                PhysicalMaterial => construction::material_assignment::begin(editor),
                Joint => construction::begin_connect(editor),
                Measure => measurement::begin(editor),
                Clearance => measurement::begin_clearance(editor),
                Section => crate::viewport::section::begin(editor),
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

pub(super) const TOOLBAR_HEIGHT: f32 = 40.;
const MORE: f32 = 32.;
const GAP: f32 = 3.;
const GROUP_GAP: f32 = 11.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Inline,
    Stacked,
    Icons,
}

impl Style {
    fn width(self, text: f32, menu: bool) -> f32 {
        let arrow = if menu { 14. } else { 0. };
        match self {
            Self::Inline => text + TOOL_ICON_SIZE + 21. + arrow,
            Self::Stacked => (text + 10. + arrow).max(43.),
            Self::Icons => 32. + arrow * 0.75,
        }
    }

    fn text(self, ui: &egui::Ui, label: &str) -> std::sync::Arc<egui::Galley> {
        let font = if self == Self::Stacked {
            egui::FontId::proportional(12.)
        } else {
            crate::ui::typography::semibold(13.)
        };
        ui.painter()
            .layout_no_wrap(label.into(), font, theme::TEXT.color())
    }
}

struct Button<'a> {
    mark: Mark,
    label: &'a str,
    help: &'a str,
    menu: bool,
    enabled: bool,
    selected: Option<bool>,
}

impl Button<'_> {
    fn show(self, ui: &mut egui::Ui, style: Style) -> egui::Response {
        let text = style.text(ui, self.label);
        let width = style.width(text.size().x, self.menu);
        let arrow = if self.menu { 7. } else { 0. };
        let height = if style == Style::Stacked {
            TOOLBAR_HEIGHT
        } else {
            32.
        };
        let response = widgets::button::toolbar_glyph(
            ui,
            self.label,
            self.help,
            self.selected,
            self.enabled,
            egui::vec2(width, height),
            |p, center, color| {
                let left = center.x - width * 0.5;
                let icon = match style {
                    Style::Inline => egui::pos2(left + 16., center.y),
                    Style::Stacked => center - egui::vec2(0., 8.5),
                    Style::Icons => center - egui::vec2(arrow * 0.7, 0.),
                };
                self.mark.paint_sized(p, icon, color, TOOL_ICON_SIZE);
                if style != Style::Icons {
                    let origin = if style == Style::Stacked {
                        center + egui::vec2(-text.size().x * 0.5 - arrow, 2.5)
                    } else {
                        egui::pos2(left + 31., center.y - text.size().y * 0.5)
                    };
                    p.galley_with_override_text_color(origin, text, color);
                }
                if self.menu {
                    chevron(
                        p,
                        egui::pos2(
                            left + width - 10.,
                            center.y + if style == Style::Stacked { 10. } else { 0. },
                        ),
                        color,
                    );
                }
            },
        );
        if self.menu {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_has_popup(egui::accesskit::HasPopup::Menu)
            });
        }
        response
    }
}

struct Entry {
    group: &'static str,
    tool: Tool,
    width: f32,
    visible: bool,
}

impl Entry {
    fn priority(&self) -> u8 {
        match self.tool {
            Component | LibraryPart | Solid | Move => 0,
            Joint | Connections | Measure => 1,
            Extrude | Revolve | Combine | Round | Capability => 2,
            Align | Import | PhysicalMaterial => 3,
            Clearance | Section => 4,
        }
    }
}

fn total(entries: &[Entry]) -> f32 {
    let mut group = None;
    let mut width = 0.;
    for entry in entries.iter().filter(|e| e.visible) {
        if let Some(previous) = group {
            width += if entry.group == previous {
                GAP
            } else {
                GROUP_GAP
            };
        }
        width += entry.width;
        group = Some(entry.group);
    }
    width
}

/// Keep the same order as the full toolbar and move secondary commands into
/// one menu. Opening that menu never switches off a preview.
fn fit(entries: &mut [Entry], available: f32) -> bool {
    if total(entries) <= available {
        return false;
    }
    while total(entries) + GAP + MORE > available {
        let Some(next) = entries
            .iter_mut()
            .filter(|e| e.visible)
            .max_by_key(|e| e.priority())
        else {
            break;
        };
        next.visible = false;
    }
    true
}

pub(crate) fn tool_mark(command: &str) -> Mark {
    COMPONENT_CATEGORIES
        .iter()
        .chain(ASSEMBLY_CATEGORIES)
        .flat_map(|(_, tools)| tools.iter())
        .find_map(|tool| {
            let (label, mark, _) = tool.presentation();
            (label == command).then_some(mark)
        })
        .unwrap_or(Mark::Icon(Icon::Solid))
}

pub(super) fn can_move_in_room(editor: &Editor) -> bool {
    super::scene::active(editor)
        && super::scene::authoring_setup(editor)
        && editor.editable()
        && !spatial::move_task_active(editor)
        && Move.availability(editor, "").0
}

pub(super) fn move_in_room(editor: &mut Editor) {
    editor.cancel_viewport_command();
    Move.activate(editor);
}

fn in_line(ui: &egui::Ui, enough_space: bool) -> Style {
    if enough_space && theme::toolbar_labels(ui.ctx()) {
        Style::Inline
    } else {
        Style::Icons
    }
}

pub(super) fn room_tools(ui: &mut egui::Ui, editor: &mut Editor) {
    let style = in_line(ui, ui.available_width() >= 224.);
    for tool in [Move, Measure] {
        let active = if tool == Move {
            spatial::move_task_active(editor) || construction::picking_placement_target(editor)
        } else {
            measurement::active(editor)
        };
        tool.show(ui, editor, style, active);
    }
}

pub(super) fn tool_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    help: &str,
    selected: bool,
    enabled: bool,
    compact: bool,
) -> egui::Response {
    Button {
        mark: Mark::Icon(icon),
        label,
        help,
        selected: Some(selected),
        enabled,
        menu: false,
    }
    .show(ui, in_line(ui, !compact))
}

impl Tool {
    fn show(self, ui: &mut egui::Ui, editor: &mut Editor, style: Style, active: bool) {
        let (label, mark, help) = self.presentation();
        let (available, help) = self.availability(editor, help);
        let response = Button {
            label,
            mark,
            help,
            enabled: available || active,
            selected: active.then_some(true),
            menu: self.is_menu(),
        }
        .show(ui, style);
        if response.clicked() {
            editor.cancel_viewport_command();
            if active {
                return;
            }
        }
        if self.is_menu() {
            widgets::submenu::popup(&response, |ui| self.menu(ui, editor));
        } else if available && response.clicked() {
            self.activate(editor);
        }
    }
}

pub(super) fn toolbar(ui: &mut egui::Ui, editor: &mut Editor, tool_active: bool) {
    let integrated = editor
        .document()
        .is_some_and(|doc| doc.kind() == Kind::Component && !doc.is_composite_component());
    let groups = if integrated {
        COMPONENT_CATEGORIES
    } else {
        ASSEMBLY_CATEGORIES
    };
    let available = ui.available_width();
    let mut style = in_line(ui, true);
    let mut entries = Vec::new();
    for &(group, tools) in groups {
        for &tool in tools {
            if tool.visible(editor, integrated) {
                let width = style.width(
                    style.text(ui, tool.presentation().0).size().x,
                    tool.is_menu(),
                );
                entries.push(Entry {
                    group,
                    tool,
                    width,
                    visible: true,
                });
            }
        }
    }
    if style == Style::Inline && total(&entries) > available {
        style = Style::Stacked;
        for entry in &mut entries {
            let tool = entry.tool;
            entry.width = style.width(
                style.text(ui, tool.presentation().0).size().x,
                tool.is_menu(),
            );
        }
    }
    let overflow = fit(&mut entries, available);
    let feature = tool_active
        .then(|| construction::active_tool_title(editor))
        .flatten();
    ui.spacing_mut().item_spacing.x = GAP;
    let mut last = None;
    for entry in entries.iter().filter(|e| e.visible) {
        if last.is_some_and(|prev| prev != entry.group) {
            let extra = GROUP_GAP - GAP;
            let center =
                ui.available_rect_before_wrap().left_center() + egui::vec2(extra * 0.5, 0.);
            ui.painter().vline(
                center.x,
                center.y - 11. ..=center.y + 11.,
                egui::Stroke::new(1., theme::DIVIDER.color()),
            );
            ui.add_space(extra);
        }
        let tool = entry.tool;
        let active = feature == Some(tool.presentation().0)
            || tool
                .command()
                .is_some_and(|command| construction::placement_target_is(editor, command));
        tool.show(ui, editor, style, active);
        last = Some(entry.group);
    }
    if overflow {
        widgets::button::toolbar_menu(
            ui,
            Icon::More,
            "More viewport tools",
            "Show the remaining tools.",
            true,
            |ui| {
                let mut last = None;
                for entry in entries.iter().filter(|e| !e.visible) {
                    if last != Some(entry.group) {
                        widgets::submenu::section(ui, entry.group);
                        last = Some(entry.group);
                    }
                    entry.tool.dropdown(ui, editor);
                }
            },
        );
    }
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
    fn narrow_toolbar_keeps_primary_tools_and_accounts_for_every_gap_and_menu() {
        for available in 32..=445 {
            let mut entries = vec![
                Entry {
                    group: "Make",
                    tool: Solid,
                    width: 78.,
                    visible: true,
                },
                Entry {
                    group: "Make",
                    tool: Import,
                    width: 83.,
                    visible: true,
                },
                Entry {
                    group: "Check",
                    tool: Measure,
                    width: 95.,
                    visible: true,
                },
                Entry {
                    group: "Check",
                    tool: Section,
                    width: 128.,
                    visible: true,
                },
            ];
            let all = total(&entries);
            let overflow = fit(&mut entries, available as f32);
            let visible = total(&entries);
            assert_eq!(overflow, (available as f32) < all);
            assert_eq!(overflow, entries.iter().any(|e| !e.visible));
            let menu = if !overflow {
                0.
            } else if visible == 0. {
                MORE
            } else {
                MORE + GAP
            };
            assert!(visible + menu <= available as f32);
            assert_eq!(entries[0].visible, available >= 113);
            if entries[1].visible {
                assert!(entries[2].visible);
            }
        }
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
