//! Contextual CAD tools along the top edge of the Design canvas.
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

const EXPANDED_SOLID_WIDTH: f32 = 1060.;
const GROUP_DIVIDER_WIDTH: f32 = 10.;
const TILE_HEIGHT: f32 = 55.;
const MORE_TOOLS: &str = "More tools";
const MODE_TABS: [(&str, &str); 2] = [("Solid", "Solid"), ("Mechanics", "Mechanics")];
pub(super) const MODE_TABS_WIDTH: f32 = 156.;
const MODE_TABS_ID: &str = "design-cad-command-group";

type FeatureEntry = (&'static str, Mark, CadCommand);
const FINISH: [FeatureEntry; 4] = [
    ("Hole", Mark::Ring, CadCommand::Hole),
    ("Fillet", Mark::Fillet, CadCommand::Fillet),
    ("Chamfer", Mark::Chamfer, CadCommand::Chamfer),
    ("Shell", Mark::Shell, CadCommand::Shell),
];
const REPEAT: [FeatureEntry; 2] = [
    ("Pattern", Mark::Icon(Icon::Grid), CadCommand::Pattern),
    ("Mirror", Mark::Mirror, CadCommand::Mirror),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Group {
    #[default]
    Solid,
    Mechanics,
}

fn shape_owner(editor: &Editor) -> bool {
    editor
        .document()
        .is_some_and(|doc| doc.kind() == Kind::Component && !doc.is_composite_component())
}

pub(super) fn has_mode_tabs(editor: &Editor) -> bool {
    shape_owner(editor)
        && !construction::feature_task_active(editor)
        && !sketch::drawing_active(editor)
}

pub(super) fn mode_tabs(ui: &mut egui::Ui) {
    ui.separator();
    let id = egui::Id::new(MODE_TABS_ID);
    let active = usize::from(group(ui) == Group::Mechanics);
    if let Some(selected) = widgets::tabs::inline(ui, id, active, &MODE_TABS) {
        ui.data_mut(|data| {
            data.insert_temp(
                id,
                if selected == 0 {
                    Group::Solid
                } else {
                    Group::Mechanics
                },
            );
        });
    }
}

pub(super) fn group(ui: &egui::Ui) -> Group {
    ui.data(|data| data.get_temp(egui::Id::new(MODE_TABS_ID)))
        .unwrap_or_default()
}

pub(super) fn canvas_toolbar(ui: &mut egui::Ui, editor: &mut Editor) {
    if construction::feature_task_active(editor) {
        return;
    }
    let vertical_margin = if sketch::drawing_active(editor) && !sketch::picking_plane(editor) {
        2
    } else {
        5
    };
    widgets::surface::Surface::Chrome
        .frame()
        .inner_margin(egui::Margin::symmetric(10, vertical_margin))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if !shape_owner(editor) {
                tool_row(ui, |ui| mechanics(ui, editor));
                return;
            }
            if sketch::picking_plane(editor) {
                sketch::choose_start_plane(ui, editor);
                return;
            }
            if sketch::active(editor) {
                sketch::canvas_tools(ui, editor);
                return;
            }
            match group(ui) {
                Group::Solid => tool_row(ui, |ui| solid(ui, editor)),
                Group::Mechanics => tool_row(ui, |ui| mechanics(ui, editor)),
            };
        });
}

fn tool_row(ui: &mut egui::Ui, tools: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), TILE_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        tools,
    );
}

fn solid(ui: &mut egui::Ui, editor: &mut Editor) {
    let toolbar_width = ui.available_width();
    let editing = editor.edit_in_progress();
    let create = viewport_tools::authoring(editor)
        && editor.editable()
        && construction::can_begin_sketch(editor);
    let create_help = if construction::import_active(editor) {
        "Wait for import preparation or cancel the import."
    } else if editing {
        "Finish or cancel the current edit first."
    } else if !editor.editable() {
        "Open an editable integrated Component in Design."
    } else {
        "Wait for the current geometry import to finish."
    };

    let selected_sketch = editor
        .selected()
        .filter(|id| {
            editor.document().is_some_and(|doc| {
                matches!(doc.definition(), Definition::Assembly(component)
                if component.sketches.iter().any(|sketch| &sketch.id == *id))
            })
        })
        .cloned();
    if command(
        ui,
        if selected_sketch.is_some() {
            "Edit Sketch"
        } else {
            "Sketch"
        },
        Mark::Icon(Icon::Sketch),
        create,
        if !create {
            create_help
        } else if selected_sketch.is_some() {
            "Open the selected Sketch for editing."
        } else {
            "Choose an origin plane or a planar face for a blank Sketch."
        },
    )
    .clicked()
    {
        if let Some(id) = selected_sketch {
            construction::open_sketch(editor, &id);
        } else {
            construction::begin_sketch(editor);
        }
    }
    let primitive = command_menu(
        ui,
        "Primitive",
        Mark::Icon(Icon::Box),
        create,
        if create {
            "Place a box, sphere or cylinder."
        } else {
            create_help
        },
    );
    widgets::submenu::popup(&primitive, |ui| construction::primitive_menu(ui, editor));
    if command(
        ui,
        "Import",
        Mark::Icon(Icon::Folder),
        create,
        if create {
            "Import a GLB mesh, a single STEP body for CAD, or a STEP assembly as rigid geometry."
        } else {
            create_help
        },
    )
    .clicked()
    {
        construction::begin_import(editor);
    }

    group_divider(ui);
    for (kind, label, mark) in [
        (sketch::SweepKind::Extrusion, "Extrude", Mark::Extrude),
        (
            sketch::SweepKind::Revolution,
            "Revolve",
            Mark::Icon(Icon::Rotate),
        ),
    ] {
        let available = create && sketch::sweep_available(editor, kind);
        let help = if !create {
            create_help
        } else if !available {
            "Finish a Sketch with a compatible closed profile first."
        } else {
            "Use a closed Sketch profile to create, join, cut or intersect a Solid."
        };
        if command(ui, label, mark, available, help).clicked() {
            construction::begin_sketch_sweep(editor, kind);
        }
    }

    let finishing_width = group_width(ui, FINISH.map(|entry| entry.0), false);
    let repeat_width = group_width(ui, REPEAT.map(|entry| entry.0), false);
    let overflow_width = group_width(ui, [MORE_TOOLS], true);
    let available = ui.available_width();
    let show_repeat =
        toolbar_width >= EXPANDED_SOLID_WIDTH && available >= finishing_width + repeat_width;
    let show_finish = show_repeat || available >= finishing_width + overflow_width;
    if show_finish {
        feature_group(ui, editor, FINISH);
    }
    if show_repeat {
        feature_group(ui, editor, REPEAT);
        return;
    }
    group_divider(ui);
    let overflow = command_menu(
        ui,
        MORE_TOOLS,
        Mark::More,
        true,
        "Open the Solid commands that are grouped at this window width.",
    );
    widgets::submenu::popup(&overflow, |ui| {
        if !show_finish {
            overflow_group(ui, editor, "Finishing", FINISH);
            widgets::submenu::separator(ui);
        }
        overflow_group(ui, editor, "Repetition", REPEAT);
    });
}

fn group_width<const N: usize>(ui: &egui::Ui, labels: [&str; N], menu: bool) -> f32 {
    let tiles: f32 = labels
        .into_iter()
        .map(|label| {
            let text = command_text(ui, label, theme::TEXT.color());
            tile_width(&text, menu)
        })
        .sum();
    GROUP_DIVIDER_WIDTH + tiles + ui.spacing().item_spacing.x * (N + 1) as f32
}

fn group_divider(ui: &mut egui::Ui) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(GROUP_DIVIDER_WIDTH, 32.), egui::Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.y_range(),
        egui::Stroke::new(1., theme::DIVIDER.color()),
    );
}

fn feature_group<const N: usize>(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    entries: [FeatureEntry; N],
) {
    group_divider(ui);
    for entry in entries {
        feature(ui, editor, entry, false);
    }
}

fn overflow_group<const N: usize>(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    label: &str,
    entries: [FeatureEntry; N],
) {
    ui.weak(label);
    for entry in entries {
        feature(ui, editor, entry, true);
    }
}

fn feature(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    (label, mark, tool): FeatureEntry,
    overflow: bool,
) {
    let enabled = construction::selected_cad_command_available(editor, tool);
    let help = if enabled {
        match tool {
            CadCommand::Hole => "Place and preview a hole on a flat face.",
            CadCommand::Fillet => "Round selected base edges.",
            CadCommand::Chamfer => "Bevel selected base edges.",
            CadCommand::Shell => "Hollow the selected CAD Solid through one or more faces.",
            CadCommand::Pattern => "Create a linear or circular pattern of an existing feature.",
            CadCommand::Mirror => "Reflect an existing feature across a plane.",
        }
    } else if matches!(tool, CadCommand::Pattern | CadCommand::Mirror)
        && !editor.has_unapplied_editor_draft()
    {
        "Select an active hole or Boolean operation in the Timeline, or select a CAD Solid."
    } else if editor.edit_in_progress() {
        "Finish or cancel the current edit first."
    } else if matches!(tool, CadCommand::Pattern | CadCommand::Mirror) {
        "Select an editable CAD Solid with an active repeatable feature."
    } else {
        "Select an editable CAD Solid with room for another feature."
    };
    let clicked = if overflow {
        widgets::submenu::command_with_glyph(
            ui,
            label,
            "",
            enabled,
            help,
            |painter, center, color| {
                mark.paint_sized(painter, center, color, 16.);
            },
        )
    } else {
        command(ui, label, mark, enabled, help).clicked()
    };
    if clicked {
        construction::begin_selected_cad_command(editor, tool);
    }
}

fn mechanics(ui: &mut egui::Ui, editor: &mut Editor) {
    let document = editor.document();
    let integrated = document
        .as_ref()
        .is_some_and(|doc| doc.kind() == Kind::Component && !doc.is_composite_component());
    let editing = editor.edit_in_progress_except_occurrence_inspection();
    let authoring = viewport_tools::authoring(editor) && editor.editable() && !editing;
    if document
        .as_ref()
        .is_some_and(|doc| doc.can_include_components())
    {
        let component = command_menu(
            ui,
            "Component",
            Mark::Icon(Icon::System),
            authoring,
            "Design a new Component or place an existing one.",
        );
        widgets::submenu::popup(&component, |ui| super::system::composition_menu(ui, editor));
    }
    let connect = authoring && spatial::connect_available(editor);
    if integrated {
        if command(
            ui,
            "Joint",
            Mark::Icon(Icon::Connect),
            connect,
            if connect {
                "Pick surfaces on two local Solids to create a Joint. Shortcut: C."
            } else {
                "Two editable local Solids are needed to create a Joint."
            },
        )
        .clicked()
        {
            construction::begin_connect(editor);
        }
    } else {
        let mounts = authoring && assembly_ui::can_connect_mounts(editor);
        let positions = authoring && assembly_ui::can_attach_at_current_positions(editor);
        let attach = command_menu(
            ui,
            "Attach",
            Mark::Icon(Icon::Connect),
            connect || mounts || positions,
            if connect || mounts || positions {
                "Choose how to connect two physical parts."
            } else {
                "Two available physical parts are needed to create a connection."
            },
        );
        widgets::submenu::popup(&attach, |ui| {
            if widgets::submenu::command(
                ui,
                Icon::Connect,
                "Connect surfaces…",
                if connect { "C" } else { "" },
                connect,
                "Choose two physical surfaces and review their attachment.",
            ) {
                construction::begin_connect(editor);
                ui.close();
            }
            assembly_ui::connections_menu(ui, editor);
        });
    }

    let has_bodies = editor
        .graph
        .as_ref()
        .is_some_and(|graph| !graph.bodies.is_empty());
    if integrated {
        let mount = command_menu(
            ui,
            "Mount",
            Mark::Icon(Icon::Focus),
            authoring && has_bodies,
            "Add a Solid to define a named mounting frame on it.",
        );
        widgets::submenu::popup(&mount, |ui| assembly_ui::mount::add_menu(ui, editor));
        let capability = command_menu(
            ui,
            "Capability",
            Mark::Icon(Icon::Hardware),
            authoring,
            "Add a physical capability to the active integrated Component.",
        );
        widgets::submenu::popup(&capability, |ui| {
            let selected = editor.selected().cloned().filter(|id| {
                document.as_ref().is_some_and(|doc| {
                    matches!(doc.definition(), Definition::Assembly(model) if model.solids.iter().any(|solid| &solid.id == id))
                })
            });
            crate::integration_ui::add_feature_menu(ui, editor, selected.as_ref());
        });
    } else {
        let attachment = editor.selected().cloned().filter(|selected| {
            document
                .as_ref()
                .and_then(|doc| doc.definition().integration())
                .is_some_and(|integration| {
                    integration
                        .attachments
                        .iter()
                        .any(|link| link.id == *selected)
                })
        });
        if command(
            ui,
            "Detach",
            Mark::Icon(Icon::Close),
            authoring && attachment.is_some(),
            "Select an attachment in Structure to disconnect the parts. The source Components stay in the assembly.",
        ).clicked() && let Some(id) = attachment && let Err(error) = assembly_ui::remove(editor, id) {
            editor.fail(error);
        }
    }

    let move_enabled = authoring && spatial::transform_available(editor);
    if command(
        ui,
        "Move",
        Mark::Icon(Icon::Move),
        move_enabled,
        if move_enabled {
            "Enter the selected object's position and rotation."
        } else {
            "Select an editable physical object to move."
        },
    )
    .clicked()
    {
        spatial::open_exact(editor);
    }

    let align = command_menu(
        ui,
        "Align",
        Mark::Align,
        authoring && spatial::alignment_available(editor),
        "Select a part to align to a plane. Shift-click more parts to align them together.",
    );
    widgets::submenu::popup(&align, |ui| spatial::alignment_menu(ui, editor));

    let measure = command_menu(
        ui,
        "Measure",
        Mark::Ruler,
        !editing
            && measurement::available(editor)
            && (has_bodies
                || crate::viewport::modeling_context::visible(editor)
                || crate::viewport::modeling_context::temporary_info(editor)
                    .next()
                    .is_some()),
        "Measure between two surface points or check the fit of two Solids.",
    );
    widgets::submenu::popup(&measure, |ui| {
        if widgets::submenu::command(
            ui,
            Icon::PointDistance,
            "Point Distance",
            "",
            true,
            "Measure the distance between two points you pick on surfaces.",
        ) {
            measurement::begin(editor);
            ui.close();
        }
        if widgets::submenu::command(
            ui,
            Icon::Clearance,
            "Clearance",
            "",
            measurement::clearance_available(editor),
            "Pick two Solids to measure minimum clearance, contact, or interference from exact geometry.",
        ) {
            measurement::begin_clearance(editor);
            ui.close();
        }
    });
}

fn command(
    ui: &mut egui::Ui,
    label: &str,
    mark: Mark,
    enabled: bool,
    help: &str,
) -> egui::Response {
    tile(
        ui,
        label,
        help,
        enabled,
        None,
        false,
        |painter, center, color| {
            mark.paint(painter, center, color);
        },
    )
}

fn command_menu(
    ui: &mut egui::Ui,
    label: &str,
    mark: Mark,
    enabled: bool,
    help: &str,
) -> egui::Response {
    tile(
        ui,
        label,
        help,
        enabled,
        None,
        true,
        |painter, center, color| {
            mark.paint(painter, center, color);
        },
    )
}

fn tile(
    ui: &mut egui::Ui,
    label: &str,
    help: &str,
    enabled: bool,
    selection: Option<bool>,
    menu: bool,
    glyph: impl FnOnce(&egui::Painter, egui::Pos2, egui::Color32),
) -> egui::Response {
    let selected = selection == Some(true);
    let color = if !enabled {
        theme::DISABLED.color()
    } else if selected {
        theme::ACCENT.color()
    } else {
        theme::TEXT.color()
    };
    let text = command_text(ui, label, color);
    let width = tile_width(&text, menu);
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .frame(false)
            .min_size(egui::vec2(width, TILE_HEIGHT)),
    );
    let painter = ui.painter().with_clip_rect(response.rect);
    if selected && enabled {
        painter.rect_filled(response.rect, theme::BUTTON_RADIUS, theme::SELECTED.color());
    } else if response.hovered() && enabled {
        painter.rect_filled(response.rect, theme::BUTTON_RADIUS, theme::HOVER.color());
    }
    let center = response.rect.center_top();
    glyph(&painter, center + egui::vec2(0., 18.), color);
    let origin = center + egui::vec2(-text.size().x / 2. - if menu { 4. } else { 0. }, 34.);
    let text_width = text.size().x;
    painter.galley(origin, text, color);
    if menu {
        let x = origin.x + text_width + 7.;
        let y = origin.y + 7.;
        painter.line_segment(
            [egui::pos2(x - 2.5, y), egui::pos2(x, y + 2.5)],
            egui::Stroke::new(1., color),
        );
        painter.line_segment(
            [egui::pos2(x, y + 2.5), egui::pos2(x + 2.5, y)],
            egui::Stroke::new(1., color),
        );
    }
    response.widget_info(|| match selection {
        Some(selected) => {
            egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, label)
        }
        None => egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label),
    });
    theme::focus(ui, &response);
    if response.has_focus() && !response.clicked() && !egui::Popup::is_any_open(ui.ctx()) {
        response.show_tooltip_text(help);
    }
    response.on_hover_text(help).on_disabled_hover_text(help)
}

fn command_text(ui: &egui::Ui, label: &str, color: egui::Color32) -> std::sync::Arc<egui::Galley> {
    ui.painter()
        .layout_no_wrap(label.into(), egui::FontId::proportional(12.), color)
}

fn tile_width(text: &egui::Galley, menu: bool) -> f32 {
    (text.size().x + if menu { 24. } else { 16. }).max(65.)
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
    let tooltip = format!("{label}\n{help}");
    widgets::button::toolbar_glyph(
        ui,
        label,
        &tooltip,
        selected,
        enabled,
        egui::vec2(if menu { 40. } else { 32. }, 32.),
        |painter, center, color| {
            if menu {
                glyph(painter, center - egui::vec2(5., 0.), color);
                let center = center + egui::vec2(10., 0.);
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
            } else {
                glyph(painter, center, color);
            }
        },
    )
}

#[derive(Clone, Copy)]
pub(crate) enum Mark {
    Icon(Icon),
    Extrude,
    Ring,
    Fillet,
    Chamfer,
    Shell,
    Mirror,
    Align,
    Ruler,
    More,
}

impl Mark {
    fn paint(self, painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
        self.paint_sized(painter, center, color, 22.);
    }

    pub(crate) fn paint_sized(
        self,
        painter: &egui::Painter,
        center: egui::Pos2,
        color: egui::Color32,
        size: f32,
    ) {
        let scale = size / 22.;
        let stroke = egui::Stroke::new(1.65 * scale, color);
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
            Self::Extrude => {
                path(&[(-9., 3.), (-9., 8.), (9., 8.), (9., 3.)]);
                line((0., 4.), (0., -9.));
                path(&[(-4., -5.), (0., -9.), (4., -5.)]);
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
            Self::More => {
                for x in [-7., 0., 7.] {
                    painter.circle_filled(point(x, 0.), 1.65 * scale, color);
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
        let wide = egui::vec2(1280., 800.);
        let draw = |editor: &mut Editor, size| {
            for _ in 0..2 {
                ui::frame_size(&ctx, editor, vec![], size);
            }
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
        let controls = draw(&mut editor, compact);
        assert!((controls["Solid"].y - controls["Component Design"].y).abs() <= 1.);
        assert!((controls["Mechanics"].y - controls["Solid"].y).abs() <= 1.);
        assert!(controls["Mechanics"].x < controls["Save"].x);
        click(&mut editor, compact, controls["Mechanics"]);
        let mechanics = draw(&mut editor, compact);
        assert!(mechanics.contains_key("Joint") && !mechanics.contains_key("Sketch"));
        click(&mut editor, compact, mechanics["Solid"]);
        let controls = draw(&mut editor, compact);
        let row = controls["Sketch"].y;
        for label in [
            "Primitive",
            "Import",
            "Extrude",
            "Revolve",
            "Hole",
            "Fillet",
            "Chamfer",
            "Shell",
            MORE_TOOLS,
        ] {
            let point = controls[label];
            assert!(
                (point.y - row).abs() <= 1. && point.x < compact.x,
                "{label}: {point:?}"
            );
        }
        assert!(!controls.contains_key("Pattern") && !controls.contains_key("Mirror"));
        click(&mut editor, compact, controls[MORE_TOOLS]);
        let menu = draw(&mut editor, compact);
        assert!(menu.contains_key("Repetition") && menu.contains_key("Mirror"));
        click(&mut editor, compact, menu["Pattern"]);
        assert!(!construction::feature_task_active(&editor));

        let expanded = draw(&mut editor, wide);
        assert!(!expanded.contains_key(MORE_TOOLS));
        assert!(!egui::Popup::is_any_open(&ctx));
        assert!((expanded["Pattern"].y - expanded["Sketch"].y).abs() <= 1.);
        assert!((expanded["Mirror"].y - expanded["Sketch"].y).abs() <= 1.);

        editor.select(ObjectId::new("plate").unwrap());
        let controls = draw(&mut editor, compact);
        click(&mut editor, compact, controls[MORE_TOOLS]);
        let menu = draw(&mut editor, compact);
        click(&mut editor, compact, menu["Pattern"]);
        let task = draw(&mut editor, compact);
        assert!(task.contains_key("Preview Pattern"));
        assert!(!task.contains_key("Mechanics"));
        assert!(!task.contains_key(MORE_TOOLS));
        assert!(editor.canvas.width() > 300.);
        assert_eq!(editor.document().unwrap().digest(), original);
    }
}
