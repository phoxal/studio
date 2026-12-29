//! System-owned values passed to a Behavior or Controller constructor.
use super::*;
use crate::powered::build::composition::{CheckedSetting, SettingShape};
use crate::source::{DesignSetting, Endpoint, Geometry, Program, ProgramSetting, Solid};
use crate::workbench::design_setting_geometry::{self, Filter};
use phoxal::model::identity::SourceDigest;
use phoxal_tooling::project::LengthDisplayUnit;
use std::path::Path;

mod value;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ValueSource {
    Literal,
    Parameter,
    Radius,
    RegionRadius,
    Distance,
    RegionDistance,
}

impl ValueSource {
    fn label(self) -> &'static str {
        match self {
            Self::Literal => "Manual value",
            Self::Parameter => "Named CAD parameter",
            Self::Radius => "Cylinder radius",
            Self::RegionRadius => "Cylinder region radius",
            Self::Distance => "Solid origin distance",
            Self::RegionDistance => "Cylinder center distance",
        }
    }

    fn filter(self) -> Filter {
        match self {
            Self::Parameter => Filter::Parameter,
            Self::Radius => Filter::Cylinder,
            Self::RegionRadius | Self::RegionDistance => Filter::CollisionCylinder,
            Self::Literal | Self::Distance => Filter::Solid,
        }
    }
}

#[derive(Clone)]
struct Draft {
    revision: SourceDigest,
    existing: bool,
    name: String,
    source: ValueSource,
    literal: String,
    typed: Option<value::Input>,
    unit: LengthDisplayUnit,
    showing_json: bool,
    detailed: bool,
    solid: Option<Endpoint>,
    other: Option<Endpoint>,
    parameter: String,
    regions: [String; 2],
    focus: bool,
    touched: bool,
    error: Option<String>,
}

impl Draft {
    fn new(
        revision: SourceDigest,
        current: Option<(&str, &ProgramSetting)>,
        unit: LengthDisplayUnit,
    ) -> Self {
        let mut draft = Self {
            revision,
            existing: current.is_some(),
            name: current.map_or_else(String::new, |(name, _)| name.into()),
            source: ValueSource::Literal,
            literal: String::new(),
            typed: None,
            unit,
            showing_json: false,
            detailed: false,
            solid: None,
            other: None,
            parameter: String::new(),
            regions: Default::default(),
            focus: true,
            touched: current.is_some(),
            error: None,
        };
        match current.map(|(_, setting)| setting) {
            Some(ProgramSetting::Literal(value)) => draft.literal.clone_from(value),
            Some(ProgramSetting::Design(DesignSetting::CadParameter { solid, name })) => {
                draft.source = ValueSource::Parameter;
                draft.solid = Some(solid.clone());
                draft.parameter.clone_from(name);
            }
            Some(ProgramSetting::Design(DesignSetting::CylinderRadius { solid, region })) => {
                draft.source = if let Some(region) = region {
                    draft.regions[0].clone_from(region);
                    ValueSource::RegionRadius
                } else {
                    ValueSource::Radius
                };
                draft.solid = Some(solid.clone());
            }
            Some(ProgramSetting::Design(DesignSetting::OriginDistance { a, b })) => {
                draft.source = ValueSource::Distance;
                draft.solid = Some(a.clone());
                draft.other = Some(b.clone());
            }
            Some(ProgramSetting::Design(DesignSetting::CylinderCenterDistance {
                a,
                a_region,
                b,
                b_region,
            })) => {
                draft.source = ValueSource::RegionDistance;
                draft.solid = Some(a.clone());
                draft.other = Some(b.clone());
                draft.regions[0].clone_from(a_region);
                draft.regions[1].clone_from(b_region);
            }
            None => {}
        }
        draft.detailed = draft.source != ValueSource::Literal;
        draft
    }

    fn declared(
        revision: SourceDigest,
        field: &CheckedSetting,
        current: Option<&ProgramSetting>,
        unit: LengthDisplayUnit,
    ) -> Self {
        let mut draft = Self::new(
            revision,
            current.map(|setting| (field.name.as_str(), setting)),
            unit,
        );
        draft.name.clone_from(&field.name);
        draft.existing = true;
        if draft.literal.is_empty() {
            draft.literal = field.default.clone().unwrap_or_default();
        }
        draft.showing_json =
            !draft.literal.is_empty() && value::check_json(field, &draft.literal, unit).is_err();
        draft.typed = Some(value::Input::new(&field.shape, &draft.literal, unit));
        draft
    }

    fn setting(&self, field: Option<&CheckedSetting>) -> Result<Option<ProgramSetting>, String> {
        if self.source == ValueSource::Literal {
            let json = match (field, &self.typed) {
                (Some(field), Some(input)) if !self.showing_json => input.json(&field.shape)?,
                _ => value::raw_json(&self.literal)?,
            };
            if let Some(field) = field {
                value::check_json(field, &json, self.range_unit())?;
            }
            return Ok(Some(ProgramSetting::Literal(json)));
        }
        Ok(self.design_setting().map(ProgramSetting::Design))
    }

    fn range_unit(&self) -> LengthDisplayUnit {
        if self.showing_json {
            LengthDisplayUnit::Metres
        } else {
            self.unit
        }
    }

    fn inline_field(&self, field: &CheckedSetting) -> bool {
        self.source == ValueSource::Literal
            && !self.showing_json
            && !self.detailed
            && self.typed.as_ref().is_some_and(value::Input::is_text)
            && !matches!(field.shape, SettingShape::Advanced)
    }

    fn design_setting(&self) -> Option<DesignSetting> {
        Some(match self.source {
            ValueSource::Literal => return None,
            ValueSource::Parameter if !self.parameter.is_empty() => DesignSetting::CadParameter {
                solid: self.solid.clone()?,
                name: self.parameter.clone(),
            },
            ValueSource::Parameter => return None,
            ValueSource::Radius => DesignSetting::CylinderRadius {
                solid: self.solid.clone()?,
                region: None,
            },
            ValueSource::RegionRadius if !self.regions[0].is_empty() => {
                DesignSetting::CylinderRadius {
                    solid: self.solid.clone()?,
                    region: Some(self.regions[0].clone()),
                }
            }
            ValueSource::Distance => DesignSetting::OriginDistance {
                a: self.solid.clone()?,
                b: self.other.clone()?,
            },
            ValueSource::RegionDistance if self.regions.iter().all(|region| !region.is_empty()) => {
                DesignSetting::CylinderCenterDistance {
                    a: self.solid.clone()?,
                    a_region: self.regions[0].clone(),
                    b: self.other.clone()?,
                    b_region: self.regions[1].clone(),
                }
            }
            ValueSource::RegionRadius | ValueSource::RegionDistance => return None,
        })
    }
}

fn draft_key(editor: &Editor, program: &Program) -> egui::Id {
    egui::Id::new((
        "operating-settings",
        &editor.active,
        &editor.occurrence,
        &program.id,
    ))
}

pub(in crate::workbench) fn editing(
    ctx: &egui::Context,
    editor: &Editor,
    program: &Program,
    revision: SourceDigest,
) -> bool {
    ctx.data(|data| data.get_temp::<Option<Draft>>(draft_key(editor, program)))
        .flatten()
        .is_some_and(|draft| draft.revision == revision)
}

pub(in crate::workbench) fn show(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    revision: SourceDigest,
    program: &Program,
) {
    let Some(owner) = editor.active.clone() else {
        return;
    };
    let declared =
        crate::software_check::displayed_settings(editor, program).map(<[CheckedSetting]>::to_vec);
    if declared.as_ref().is_some_and(Vec::is_empty) && program.settings.is_empty() {
        return;
    }
    let key = draft_key(editor, program);
    let mut draft = ui
        .data_mut(|data| data.remove_temp::<Option<Draft>>(key))
        .flatten()
        .filter(|draft| draft.revision == revision);
    let editable = editor.editable() && !editor.edit_in_progress();
    let count = declared.as_ref().map_or(program.settings.len(), Vec::len);
    let title = if count == 0 {
        "Operating settings".into()
    } else {
        format!("Operating settings ({count})")
    };
    ui.add_space(theme::GAP);
    egui::CollapsingHeader::new(title)
        .id_salt(key)
        .default_open(count > 0)
        .show(ui, |ui| {
            ui.weak(if editor.editable() {
                "Owned by this System."
            } else {
                "System settings · Read-only"
            });
            if let Some(current) = draft.take_if(|draft| {
                draft.existing
                    && !declared.as_ref().is_some_and(|fields| {
                        fields
                            .iter()
                            .any(|field| field.name == draft.name && draft.inline_field(field))
                    })
            }) {
                let field = declared
                    .as_ref()
                    .and_then(|fields| fields.iter().find(|field| field.name == current.name));
                draft = edit_row(ui, editor, &owner, program, current, field, editable);
                return;
            }
            if let Some(declared) = &declared {
                for field in declared {
                    let setting = program.settings.get(&field.name);
                    if let Some(current) = draft.take_if(|draft| draft.name == field.name) {
                        draft = edit_inline(ui, editor, &owner, program, current, field, editable);
                        continue;
                    }
                    setting_row(
                        ui,
                        editor,
                        revision,
                        (&field.name, setting, Some(field)),
                        &mut draft,
                    );
                }
            } else {
                ui.weak(if crate::software_check::building(editor) {
                    "Reading the Rust settings…"
                } else {
                    "Validate to load the Rust fields and units."
                });
            }

            let unknown = program.settings.iter().filter(|(name, _)| {
                declared
                    .as_ref()
                    .is_none_or(|fields| !fields.iter().any(|field| field.name == **name))
            });
            if declared.is_none() {
                for (name, setting) in unknown {
                    setting_row(
                        ui,
                        editor,
                        revision,
                        (name, Some(setting), None),
                        &mut draft,
                    );
                }
            } else if unknown.clone().next().is_some() {
                ui.collapsing("Undeclared overrides", |ui| {
                    ui.weak("These overrides have no matching field in the checked Rust settings.");
                    for (name, setting) in unknown {
                        setting_row(
                            ui,
                            editor,
                            revision,
                            (name, Some(setting), None),
                            &mut draft,
                        );
                    }
                });
            }
            if declared.is_none() && editable {
                ui.collapsing("Advanced", |ui| {
                    if widgets::button::icon_action(
                        ui,
                        Icon::Plus,
                        "Add JSON override",
                        widgets::Action::Ordinary,
                        draft.is_none(),
                    )
                    .clicked()
                    {
                        draft = Some(Draft::new(revision, None, editor.length_display_unit()));
                    }
                    if let Some(new) = draft.take_if(|draft| !draft.existing) {
                        draft = edit_row(ui, editor, &owner, program, new, None, editable);
                    }
                });
            }
        });
    if let Some(draft) = draft {
        ui.data_mut(|data| data.insert_temp(key, Some(draft)));
    }
}

fn edit_inline(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    owner: &Path,
    program: &Program,
    mut draft: Draft,
    field: &CheckedSetting,
    editable: bool,
) -> Option<Draft> {
    let id = ui.make_persistent_id(("setting-value", &field.name));
    let focused = ui.memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id));
    if focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        ui.memory_mut(|memory| memory.surrender_focus(id));
        return None;
    }
    let label = field_label(&field.name);
    let input = draft.typed.as_mut().expect("inline typed property");
    let response = ui
        .add_enabled_ui(editable, |ui| {
            input
                .text_field(ui, &field.shape, &label, |edit| edit.id(id))
                .expect("inline text field")
        })
        .inner;
    if draft.focus {
        response.request_focus();
    }
    draft.focus = false;
    if response.changed() {
        draft.touched = true;
        draft.error = None;
    }
    let confirmed =
        focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    let previous = program.settings.get(&field.name);
    let clear = ui
        .horizontal_wrapped(|ui| {
            let clear = previous.is_some()
                && widgets::button::action(
                    ui,
                    if field.default.is_some() {
                        "Use default"
                    } else {
                        "Clear override"
                    },
                    widgets::Action::Toolbar,
                    editable,
                )
                .clicked();
            if field.public
                && matches!(&field.shape, SettingShape::Quantity(unit) if unit == "m")
                && widgets::button::action(ui, "Value source…", widgets::Action::Toolbar, editable)
                    .clicked()
            {
                draft.detailed = true;
                draft.focus = true;
            } else {
                json_mode(ui, &mut draft, Some(field), editable);
            }
            clear
        })
        .inner;
    if clear {
        match change(editor, owner, program, field.name.clone(), None) {
            Ok(()) => return None,
            Err(error) => draft.error = Some(error),
        }
        return Some(draft);
    }
    if draft.showing_json || draft.detailed {
        return Some(draft);
    }
    let setting = draft.setting(Some(field));
    if editable && (confirmed || response.lost_focus()) {
        match setting.as_ref() {
            Ok(Some(setting)) => {
                let unchanged = previous == Some(setting)
                    || previous.is_none() && field.default.as_ref().is_some_and(|default| {
                        matches!(setting, ProgramSetting::Literal(value) if value == default)
                    });
                if unchanged {
                    return None;
                }
                match change(
                    editor,
                    owner,
                    program,
                    field.name.clone(),
                    Some(setting.clone()),
                ) {
                    Ok(()) => return None,
                    Err(error) => draft.error = Some(error),
                }
            }
            _ if confirmed => response.request_focus(),
            _ => {}
        }
    }
    if let Some(error) = setting
        .as_ref()
        .err()
        .filter(|_| draft.touched)
        .or(draft.error.as_ref())
    {
        ui.colored_label(theme::ERROR.color(), error);
    }
    if !field.description.is_empty() {
        ui.weak(&field.description);
    }
    Some(draft)
}

pub(in crate::workbench) fn overrides(ui: &mut egui::Ui, program: &Program) {
    for (name, setting) in &program.settings {
        let value = match setting {
            ProgramSetting::Literal(json) => json.as_str(),
            ProgramSetting::Design(_) => "Linked to geometry",
        };
        ui.label(format!("{name} · {value} (override)"));
    }
}

pub(in crate::workbench) fn contract(ui: &mut egui::Ui, field: &CheckedSetting) {
    let initial = field.default.as_ref().map_or_else(
        || "Required".into(),
        |json| format!("Default {}", value::display(&field.shape, json, ui.ctx())),
    );
    ui.label(format!("{} · {initial}", field.name));
    if let Some((min, max)) = field.range {
        let unit = match &field.shape {
            SettingShape::Quantity(unit) => unit.as_str(),
            _ => "",
        };
        ui.weak(format!("{min} to {max} {unit}"));
    }
    if !field.description.is_empty() {
        ui.weak(&field.description);
    }
}

fn setting_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    revision: SourceDigest,
    (name, setting, field): (&str, Option<&ProgramSetting>, Option<&CheckedSetting>),
    draft: &mut Option<Draft>,
) {
    let editable = editor.editable() && !editor.edit_in_progress();
    ui.push_id(name, |ui| {
        ui.add_space(theme::GAP);
        let enabled = editable && draft.is_none();
        let label = field_label(name);
        ui.horizontal(|ui| {
            let edit_width = widgets::button::action_size(ui, "Edit").x;
            let width = (ui.available_width() - edit_width - ui.spacing().item_spacing.x).max(0.);
            ui.allocate_ui_with_layout(
                egui::vec2(width, theme::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_width(width);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&label).font(ui::typography::semibold(12.)),
                        )
                        .truncate(),
                    )
                    .on_hover_text(
                        field
                            .filter(|field| !field.description.is_empty())
                            .map_or(name, |field| field.description.as_str()),
                    );
                },
            );
            let edit = widgets::button::action(ui, "Edit", widgets::Action::Toolbar, enabled)
                .on_hover_text(format!("Edit {label}"));
            ui.ctx()
                .accesskit_node_builder(edit.id, |node| node.set_label(format!("Edit {label}")));
            if edit.clicked() {
                let unit = editor.length_display_unit();
                *draft = Some(field.map_or_else(
                    || Draft::new(revision, setting.map(|setting| (name, setting)), unit),
                    |field| Draft::declared(revision, field, setting, unit),
                ));
            }
        });
        match setting {
            Some(ProgramSetting::Literal(json)) => {
                ui.label(field.map_or_else(
                    || json.clone(),
                    |field| value::display(&field.shape, json, ui.ctx()),
                ));
            }
            Some(ProgramSetting::Design(design)) => {
                let (source, address) = design_reference(editor, design);
                let endpoints = match design {
                    DesignSetting::CadParameter { solid, .. }
                    | DesignSetting::CylinderRadius { solid, .. } => [Some(solid), None],
                    DesignSetting::OriginDistance { a, b }
                    | DesignSetting::CylinderCenterDistance { a, b, .. } => [Some(a), Some(b)],
                };
                let bodies =
                    design_setting_geometry::reveal_bodies(editor, endpoints.into_iter().flatten());
                let measurement = design_value(editor, design);
                ui.horizontal_wrapped(|ui| {
                    if let Ok(metres) = measurement {
                        ui.label(display_length(ui, editor, metres));
                    }
                    if let Some(bodies) = bodies {
                        let reveal = widgets::button::action(
                            ui,
                            "Reveal geometry",
                            widgets::Action::Toolbar,
                            draft.is_none(),
                        )
                        .on_hover_text(format!("Reveal the geometry for {label}."));
                        ui.ctx().accesskit_node_builder(reveal.id, |node| {
                            node.set_label(format!("Reveal {label} geometry"))
                        });
                        if reveal.clicked() {
                            design_setting_geometry::reveal(
                                editor,
                                label,
                                source.replace('\n', " ↔ "),
                                bodies,
                            );
                        }
                    }
                });
                ui.weak(source).on_hover_text(address);
                if let Err(error) = measurement {
                    ui.colored_label(theme::ERROR.color(), error);
                }
            }
            None => {
                if let Some(field) = field {
                    if let Some(json) = &field.default {
                        ui.label(value::display(&field.shape, json, ui.ctx()));
                        ui.weak("Rust default");
                    } else if matches!(field.shape, SettingShape::Optional(_)) {
                        ui.weak("Unset · Optional");
                    } else {
                        ui.colored_label(theme::WARNING.color(), "Value required");
                    }
                }
            }
        }
        if let Some(field) = field
            && !matches!(setting, Some(ProgramSetting::Design(_)))
            && !field.description.is_empty()
        {
            ui.weak(&field.description);
        }
    });
}

fn field_label(name: &str) -> String {
    let label = name.replace('_', " ");
    let mut chars = label.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn edit_row(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    owner: &Path,
    program: &Program,
    mut draft: Draft,
    field: Option<&CheckedSetting>,
    editable: bool,
) -> Option<Draft> {
    ui.group(|ui| {
        if draft.focus {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
        ui.add_enabled_ui(editable, |ui| {
            if draft.existing {
                ui.label(egui::RichText::new(field_label(&draft.name)).strong());
            } else {
                let name = widgets::text_field::labeled(ui, "Rust field", &mut draft.name);
                if draft.focus {
                    name.request_focus();
                }
                if name.changed() {
                    draft.error = None;
                }
            }
            if let Some(field) = field
                && !field.description.is_empty()
            {
                ui.weak(&field.description);
            }
            value_fields(ui, editor, program, &mut draft, field);
            if draft.source == ValueSource::Literal
                && let Some(field) = field
                && let Some((min, max)) = field.range
            {
                let range = value::display_range(&field.shape, min, max, draft.range_unit());
                ui.weak(format!("Allowed range {range}"));
            }
            draft.focus = false;
        });
        let setting = draft.setting(field);
        let value_error = match &setting {
            Ok(Some(ProgramSetting::Design(design))) => match design_value(editor, design) {
                Ok(metres) => {
                    let length = display_length(ui, editor, metres);
                    ui.weak(format!("{length} · Initial placement"));
                    None
                }
                Err(error) => Some(error.clone()),
            },
            Err(error) => Some(error.clone()),
            _ => None,
        };
        if let Some(error) = value_error
            .as_ref()
            .filter(|_| draft.touched)
            .or(draft.error.as_ref())
        {
            ui.colored_label(theme::ERROR.color(), error);
        }
        let setting = setting.ok().flatten();
        let close = ui
            .horizontal_wrapped(|ui| {
                let name = draft.name.trim();
                let apply = widgets::button::action(
                    ui,
                    "Apply",
                    widgets::Action::Primary,
                    editable && !name.is_empty() && setting.is_some() && value_error.is_none(),
                );
                if widgets::button::action(ui, "Cancel", widgets::Action::Ordinary, true).clicked()
                {
                    return true;
                }
                if apply.clicked()
                    && let Some(setting) = setting
                {
                    if !draft.existing && program.settings.contains_key(name) {
                        draft.error = Some("This field already has a setting.".into());
                    } else if program.settings.get(name) == Some(&setting) {
                        return true;
                    } else {
                        match change(editor, owner, program, name.into(), Some(setting)) {
                            Ok(()) => return true,
                            Err(error) => draft.error = Some(error),
                        }
                    }
                }
                false
            })
            .inner;
        if close {
            return None;
        }
        let cleared = ui
            .horizontal(|ui| {
                let name = draft.name.trim();
                if program.settings.contains_key(name)
                    && widgets::button::action(
                        ui,
                        if field.is_some_and(|field| field.default.is_some()) {
                            "Use default"
                        } else {
                            "Clear override"
                        },
                        widgets::Action::Toolbar,
                        editable,
                    )
                    .clicked()
                {
                    match change(editor, owner, program, name.into(), None) {
                        Ok(()) => return true,
                        Err(error) => draft.error = Some(error),
                    }
                }
                if draft.source == ValueSource::Literal {
                    json_mode(ui, &mut draft, field, editable);
                }
                false
            })
            .inner;
        (!cleared).then_some(draft)
    })
    .inner
}

fn value_fields(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    program: &Program,
    draft: &mut Draft,
    field: Option<&CheckedSetting>,
) {
    let mut source = draft.source;
    if field.is_none_or(|field| {
        field.public && matches!(&field.shape, SettingShape::Quantity(unit) if unit == "m")
    }) || source != ValueSource::Literal
    {
        widgets::form::stacked_choice(ui, "value-source", "Value source", source.label(), |ui| {
            for option in [
                ValueSource::Literal,
                ValueSource::Parameter,
                ValueSource::Radius,
                ValueSource::RegionRadius,
                ValueSource::Distance,
                ValueSource::RegionDistance,
            ] {
                widgets::form::menu_choice(ui, &mut source, option, option.label());
            }
        });
    }
    if source != draft.source {
        if source == ValueSource::Literal
            && field.is_none_or(
                |field| matches!(&field.shape, SettingShape::Quantity(unit) if unit == "m"),
            )
            && let Some(measured) = draft
                .design_setting()
                .and_then(|binding| design_value(editor, &binding).ok())
        {
            draft.literal = measured.to_string();
            draft.typed = field.map(|_| value::Input::measured_length(measured, draft.unit));
            draft.showing_json = false;
        }
        draft.source = source;
        draft.error = None;
        draft.touched = false;
        draft.solid = None;
        draft.other = None;
        draft.parameter.clear();
        draft.regions = Default::default();
    }
    if draft.source == ValueSource::Literal {
        let length = field.map_or_else(
            || {
                matches!(
                    program.settings.get(&draft.name),
                    Some(ProgramSetting::Design(_))
                )
            },
            |field| value::length_json(&field.shape),
        );
        literal_field(ui, draft, field, length);
        return;
    }

    let Some(graph) = &editor.graph else {
        ui.weak("No Component Solids are available.");
        return;
    };
    let filter = draft.source.filter();
    let solids = graph
        .bodies
        .iter()
        .filter_map(|(address, body)| {
            let path = address.scope.strip_prefix(editor.occurrence.as_slice())?;
            (!path.is_empty() && filter.accepts(&body.solid)).then(|| {
                (
                    Endpoint::Body {
                        path: path.to_vec(),
                        solid: address.object.clone(),
                    },
                    &body.solid,
                )
            })
        })
        .collect::<Vec<_>>();
    if solids.is_empty() {
        ui.weak("No Solid supports this value source.");
        return;
    }
    let distance = matches!(
        draft.source,
        ValueSource::Distance | ValueSource::RegionDistance
    );
    let regions = matches!(
        draft.source,
        ValueSource::RegionRadius | ValueSource::RegionDistance
    );
    let reply = egui::Id::new((
        "setting-geometry",
        &editor.active,
        &editor.occurrence,
        &program.id,
        &draft.name,
        draft.revision,
    ));
    let (changed, pick_first) = choose_solid(
        ui,
        editor,
        if distance { "First Solid" } else { "Solid" },
        &mut draft.solid,
        &solids,
        reply.with(false),
    );
    if changed {
        draft.parameter.clear();
        draft.regions[0].clear();
        draft.error = None;
        draft.touched = true;
    }
    if regions {
        draft.touched |= choose_region(
            ui,
            editor,
            if distance {
                "First cylinder region"
            } else {
                "Cylinder region"
            },
            &solids,
            draft.solid.as_ref(),
            &mut draft.regions[0],
        );
    }
    let (changed, pick_second) = if distance {
        choose_solid(
            ui,
            editor,
            "Second Solid",
            &mut draft.other,
            &solids,
            reply.with(true),
        )
    } else {
        (false, false)
    };
    if changed {
        draft.regions[1].clear();
        draft.error = None;
        draft.touched = true;
    }
    if draft.source == ValueSource::RegionDistance {
        draft.touched |= choose_region(
            ui,
            editor,
            "Second cylinder region",
            &solids,
            draft.other.as_ref(),
            &mut draft.regions[1],
        );
    }
    if draft.source == ValueSource::Parameter
        && let Some((_, solid)) = solids
            .iter()
            .find(|(solid, _)| Some(solid) == draft.solid.as_ref())
        && let Geometry::Cad(cad) = &solid.geometry
    {
        let label = ui.label("CAD parameter");
        let width = ui.available_width().min(400.);
        egui::ComboBox::from_id_salt("cad-parameter")
            .width(width)
            .truncate()
            .selected_text(if draft.parameter.is_empty() {
                "Choose a parameter"
            } else {
                &draft.parameter
            })
            .show_ui(ui, |ui| {
                for parameter in &cad.parameters {
                    if choose_option(
                        ui,
                        width,
                        draft.parameter == parameter.name,
                        &parameter.name,
                    ) {
                        draft.parameter.clone_from(&parameter.name);
                        draft.error = None;
                        draft.touched = true;
                    }
                }
            })
            .response
            .labelled_by(label.id);
    }
    if pick_first || pick_second {
        let guidance = match (draft.source, pick_second) {
            (ValueSource::Radius, _) => "Click a cylindrical Solid.",
            (ValueSource::RegionRadius, _) => "Click a Solid with collision cylinders.",
            (ValueSource::RegionDistance, false) => {
                "Click the first Solid with collision cylinders."
            }
            (ValueSource::RegionDistance, true) => {
                "Click the second Solid with collision cylinders."
            }
            (ValueSource::Parameter, _) => "Click a Solid with named CAD parameters.",
            (_, true) => "Click the second Solid for the origin distance.",
            _ => "Click the first Solid for the origin distance.",
        };
        design_setting_geometry::pick(
            editor,
            field_label(&draft.name),
            filter,
            guidance,
            reply.with(pick_second),
        );
    }
}

fn literal_field(
    ui: &mut egui::Ui,
    draft: &mut Draft,
    field: Option<&CheckedSetting>,
    length: bool,
) {
    let changed =
        if let (false, Some(field), Some(input)) = (draft.showing_json, field, &mut draft.typed) {
            input.show(ui, &field.shape, "Value", draft.focus)
        } else {
            let label = if length {
                "JSON value (m)"
            } else {
                "JSON value"
            };
            let response = widgets::text_field::labeled(ui, label, &mut draft.literal);
            if draft.focus && draft.existing {
                response.request_focus();
            }
            response.changed()
        };
    if changed {
        draft.error = None;
        draft.touched = true;
    }
}

fn json_mode(ui: &mut egui::Ui, draft: &mut Draft, field: Option<&CheckedSetting>, editable: bool) {
    if let Some(field) = field
        && !matches!(field.shape, SettingShape::Advanced)
        && widgets::button::action(
            ui,
            if draft.showing_json {
                "Edit value"
            } else {
                "Edit JSON"
            },
            widgets::Action::Toolbar,
            editable,
        )
        .clicked()
    {
        if draft.showing_json {
            draft.typed = Some(value::Input::new(&field.shape, &draft.literal, draft.unit));
        } else if let Some(Ok(json)) = draft.typed.as_ref().map(|input| input.json(&field.shape)) {
            draft.literal = json;
        }
        draft.showing_json = !draft.showing_json;
        draft.focus = true;
        draft.error = None;
    }
}

fn choose_solid(
    ui: &mut egui::Ui,
    editor: &Editor,
    label: &str,
    selected: &mut Option<Endpoint>,
    solids: &[(Endpoint, &Solid)],
    reply: egui::Id,
) -> (bool, bool) {
    let picked = ui
        .data_mut(|data| data.remove_temp::<Option<Endpoint>>(reply))
        .flatten();
    let changed = picked.is_some_and(|endpoint| {
        if selected.as_ref() == Some(&endpoint)
            || !solids.iter().any(|(candidate, _)| candidate == &endpoint)
        {
            return false;
        }
        *selected = Some(endpoint);
        true
    });
    let (label, pick) = ui
        .horizontal(|ui| {
            let caption = ui.label(label);
            let pick = ui
                .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let button = widgets::button::action(
                        ui,
                        "Pick in viewport",
                        widgets::Action::Toolbar,
                        true,
                    );
                    ui.ctx().accesskit_node_builder(button.id, |node| {
                        node.set_label(format!("Pick {label} in viewport"))
                    });
                    button.clicked()
                })
                .inner;
            (caption, pick)
        })
        .inner;
    let width = ui.available_width().min(400.);
    let selected_text = selected.as_ref().map_or_else(
        || "Choose a Solid".into(),
        |solid| solid_label(editor, solid),
    );
    let choices = egui::ComboBox::from_id_salt(label.id)
        .width(width)
        .truncate()
        .selected_text(&selected_text)
        .show_ui(ui, |ui| {
            let mut changed = false;
            for (endpoint, _) in solids {
                let name = solid_label(editor, endpoint);
                if choose_option(ui, width, selected.as_ref() == Some(endpoint), &name) {
                    *selected = Some(endpoint.clone());
                    changed = true;
                }
            }
            changed
        });
    choices
        .response
        .labelled_by(label.id)
        .on_hover_text(match selected.as_ref() {
            Some(endpoint) => format!("{selected_text}\n{endpoint}"),
            None => selected_text,
        });
    (changed || choices.inner.unwrap_or(false), pick)
}

fn choose_region(
    ui: &mut egui::Ui,
    editor: &Editor,
    label: &str,
    solids: &[(Endpoint, &Solid)],
    endpoint: Option<&Endpoint>,
    selected: &mut String,
) -> bool {
    let Some((_, solid)) = solids
        .iter()
        .find(|(candidate, _)| Some(candidate) == endpoint)
    else {
        return false;
    };
    ui.horizontal(|ui| {
        ui.label("Region");
        let width = ui.available_width().min(360.);
        let choices = egui::ComboBox::from_id_salt(label)
            .width(width)
            .truncate()
            .selected_text(if selected.is_empty() {
                "Choose a region"
            } else {
                selected.as_str()
            })
            .show_ui(ui, |ui| {
                let menu_width = width.max(240.);
                for (name, cylinder) in solid.collision_cylinders() {
                    let radius = display_length(ui, editor, cylinder.radius);
                    if choose_option(
                        ui,
                        menu_width,
                        selected == name,
                        &format!("{name} · {radius} radius"),
                    ) {
                        *selected = name.to_owned();
                        return true;
                    }
                }
                false
            });
        ui.ctx()
            .accesskit_node_builder(choices.response.id, |node| node.set_label(label));
        choices.response.on_hover_text(selected.as_str());
        choices.inner.unwrap_or(false)
    })
    .inner
}

fn choose_option(ui: &mut egui::Ui, width: f32, selected: bool, label: &str) -> bool {
    let button = egui::Button::selectable(selected, label).truncate();
    let clicked = ui
        .add_sized([width, theme::CONTROL_HEIGHT], button)
        .on_hover_text(label)
        .clicked();
    if clicked {
        ui.close();
    }
    clicked
}

fn design_value(editor: &Editor, design: &DesignSetting) -> Result<f64, String> {
    let graph = editor.graph.as_ref().ok_or("No assembly is available.")?;
    phoxal_geometry::design_settings::resolve(graph, &editor.occurrence, design)
}

fn solid_label(editor: &Editor, endpoint: &Endpoint) -> String {
    editor.document().map_or_else(
        || endpoint.to_string(),
        |doc| {
            crate::workbench::relationships::label(
                &doc,
                editor.resolved.as_ref(),
                &editor.occurrence,
                endpoint,
            )
        },
    )
}

fn design_reference(editor: &Editor, design: &DesignSetting) -> (String, String) {
    match design {
        DesignSetting::CadParameter { solid, name } => (
            format!("{} · {name}", solid_label(editor, solid)),
            format!("{solid} · {name}"),
        ),
        DesignSetting::CylinderRadius {
            solid,
            region: None,
        } => (
            solid_label(editor, solid),
            format!("Cylinder radius · {solid}"),
        ),
        DesignSetting::CylinderRadius {
            solid,
            region: Some(region),
        } => (
            format!("{} · {region}", solid_label(editor, solid)),
            format!("Collision cylinder radius · {solid} · {region}"),
        ),
        DesignSetting::OriginDistance { a, b } => (
            format!("{} ↔ {}", solid_label(editor, a), solid_label(editor, b)),
            format!("Solid origin distance · {a} ↔ {b}"),
        ),
        DesignSetting::CylinderCenterDistance {
            a,
            a_region,
            b,
            b_region,
        } => (
            format!(
                "{} · {a_region}\n{} · {b_region}",
                solid_label(editor, a),
                solid_label(editor, b),
            ),
            format!("Cylinder centers · {a} · {a_region} ↔ {b} · {b_region}"),
        ),
    }
}

fn display_length(ui: &egui::Ui, editor: &Editor, metres: f64) -> String {
    ui::quantity::display_length_with_precision(ui.ctx(), metres, editor.preferences.decimals)
}

fn change(
    editor: &mut Editor,
    owner: &Path,
    program: &Program,
    name: String,
    value: Option<ProgramSetting>,
) -> Result<(), String> {
    let edit = Edit::SetProgramSetting {
        program: program.id.clone(),
        name,
        value,
    };
    if let Some(warning) = editor.apply_to_checked(owner, &[edit], |_| Ok(()))? {
        editor.fail(warning);
    }
    Ok(())
}
