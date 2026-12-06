//! Floating layout shared by modeling transactions.
use super::{egui, widgets};
use crate::ui::{icons::Icon, theme};

pub(super) fn panel<R>(
    root: &mut egui::Ui,
    title: &str,
    target: &str,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let canvas = root
        .data(|data| data.get_temp(egui::Id::new("object-editor-canvas")))
        .unwrap_or_else(|| root.available_rect_before_wrap());
    crate::ui::panels::WorkspacePanel::Inspector
        .show(
            root.ctx(),
            canvas,
            egui::Id::new(("cad-feature-task", title)),
            root.is_enabled(),
            |ui| {
                widgets::dialog::header(ui, Icon::Solid, title, target);
                widgets::numeric::form_scope(ui, contents)
            },
        )
        .1
}

pub(super) fn body<R>(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let height = (ui.available_height() - theme::CONTROL_HEIGHT - 2. * theme::GAP - 1.).max(0.);
    ui.scope(|ui| {
        ui.spacing_mut().scroll = theme::solid_scroll_style();
        egui::ScrollArea::vertical()
            .id_salt("cad-feature-fields")
            .max_height(height)
            .min_scrolled_height(0.)
            .auto_shrink([false, false])
            .show(ui, contents)
            .inner
    })
    .inner
}

pub(super) struct Actions {
    pub(super) accept: bool,
    pub(super) cancel: bool,
}

pub(super) fn preview_swatch(ui: &mut egui::Ui, label: &str, color: [f64; 4]) {
    let [red, green, blue, _] = color.map(|channel| (channel * 255.).round() as u8);
    ui.horizontal(|ui| {
        let (swatch, _) = ui.allocate_exact_size(egui::vec2(12., 12.), egui::Sense::hover());
        ui.painter()
            .rect_filled(swatch, 2., egui::Color32::from_rgb(red, green, blue));
        ui.label(label);
    });
}

pub(super) fn actions(ui: &mut egui::Ui, primary: &str, enabled: bool) -> Actions {
    ui.separator();
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let accept =
            widgets::button::action(ui, primary, widgets::Action::Primary, enabled).clicked();
        let cancel = widgets::button::action(ui, "Cancel", widgets::Action::Ordinary, true)
            .on_hover_text("Discard this feature without applying it.")
            .clicked();
        Actions { accept, cancel }
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Editor;
    use crate::construction::{self, CadCommand, sketch::SweepKind};
    use crate::ui_qualification::{context, frame_size};
    use phoxal::model::identity::ObjectId;

    #[test]
    fn modeling_transactions_share_the_bottom_actions_at_minimum_size() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Linkage">
  <sketch id="layout" label="Plate layout" plane="xy">
    <profile id="plate"><rectangle y="20 mm" width="60 mm" height="20 mm"/></profile>
  </sketch>
  <solid id="bracket" label="Bracket" geometry="cad"><cad>
    <box id="stock" size="0.08 0.06 0.012"/>
    <hole id="pilot" center="0 0" diameter="4 mm" side="+Z" depth="through"/>
  </cad></solid>
  <primary body="bracket"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let before = editor.document().unwrap().digest();
        let ctx = context();
        let size = egui::vec2(1024., 640.);
        let mut footer_y: Option<f32> = None;
        let mut check = |editor: &mut Editor, primary: &str| {
            assert!(construction::feature_task_active(editor));
            frame_size(&ctx, editor, vec![], size);
            let controls = frame_size(&ctx, editor, vec![], size);
            assert!(editor.canvas.width() > 300., "{primary} hides the viewport");
            for label in [
                "Save",
                "Open Simulation",
                "Create Scenario",
                "Finish Sketch",
                "Show viewport",
            ] {
                assert!(
                    !controls.contains_key(label),
                    "{label} competes with {primary}"
                );
            }
            let accept = controls[primary];
            let cancel = controls["Cancel"];
            assert!(
                accept.x > size.x - 240. && accept.y > editor.canvas.bottom() - 43.,
                "{accept:?}"
            );
            assert!(cancel.x < accept.x && (cancel.y - accept.y).abs() <= 1.);
            if let Some(y) = footer_y {
                assert!((y - accept.y).abs() <= 1., "{primary} moved its footer");
            } else {
                footer_y = Some(accept.y);
            }
            construction::cancel(editor);
            assert_eq!(editor.document().unwrap().digest(), before);
        };
        for sweep in [SweepKind::Extrusion, SweepKind::Revolution] {
            editor.select(ObjectId::new("layout").unwrap());
            construction::begin_sketch_sweep(&mut editor, sweep);
            check(&mut editor, "Create Solid");
        }
        for (command, label) in [
            (CadCommand::Hole, "Preview Hole"),
            (CadCommand::Fillet, "Preview Fillet"),
            (CadCommand::Chamfer, "Preview Chamfer"),
            (CadCommand::Shell, "Preview Shell"),
            (CadCommand::Pattern, "Preview Pattern"),
            (CadCommand::Mirror, "Preview Mirror"),
        ] {
            editor.select(ObjectId::new("bracket").unwrap());
            construction::begin_selected_cad_command(&mut editor, command);
            check(&mut editor, label);
        }
    }
}
