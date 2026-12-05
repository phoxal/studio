//! Docked layout shared by modeling transactions.
use super::{egui, widgets};
use crate::ui::{icons::Icon, theme};

pub(super) fn panel<R>(
    root: &mut egui::Ui,
    title: &str,
    target: &str,
    contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let maximum = (root.available_width() - 300.).clamp(240., 420.);
    egui::Panel::right("cad-feature-task")
        .default_size(296_f32.min(maximum))
        .size_range(240. ..=maximum)
        .resizable(true)
        .frame(
            widgets::surface::Surface::Properties
                .frame()
                .inner_margin(12.),
        )
        .show(root, |ui| {
            widgets::dialog::header(ui, Icon::Solid, title, target);
            widgets::numeric::form_scope(ui, contents)
        })
        .inner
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
    use crate::construction::{self, CadCommand};
    use crate::ui_qualification::{context, frame_size};
    use phoxal::model::identity::ObjectId;

    #[test]
    fn viewport_tools_keep_the_primary_actions_inside_the_minimum_canvas() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("component.xml");
        std::fs::write(
            &path,
            r#"<component schema="1" uid="uid://aeaqcaibaeaqcaibaeaqcaibae" name="Linkage">
  <solid id="bracket" label="Bracket" geometry="cad"><cad>
    <box id="stock" size="0.08 0.06 0.012"/>
    <hole id="pilot" center="0 0" diameter="4 mm" side="+Z" depth="through"/>
  </cad></solid>
  <primary body="bracket"/>
</component>"#,
        )
        .unwrap();
        let mut editor = Editor::testing(crate::documents::DocumentSession::open(path).unwrap());
        let original = editor.document().unwrap().digest();
        let ctx = context();
        let size = egui::vec2(1024., 640.);
        for (command, confirm) in [
            (CadCommand::Hole, "Add Hole"),
            (CadCommand::Fillet, "Add Fillet"),
            (CadCommand::Chamfer, "Add Chamfer"),
            (CadCommand::Shell, "Add Shell"),
            (CadCommand::Pattern, "Add Pattern"),
            (CadCommand::Mirror, "Preview Mirror"),
        ] {
            editor.select(ObjectId::new("bracket").unwrap());
            construction::begin_selected_cad_command(&mut editor, command);
            assert!(construction::feature_task_active(&editor));
            frame_size(&ctx, &mut editor, vec![], size);
            let controls = frame_size(&ctx, &mut editor, vec![], size);
            let accept = controls[confirm];
            let cancel = controls["Cancel"];
            assert!(editor.canvas.width() > 300., "{confirm} hides the viewport");
            if construction::feature_uses_canvas(&editor) {
                assert!(editor.canvas.contains(accept) && editor.canvas.contains(cancel));
            } else {
                assert!(accept.x > size.x - 240. && accept.y > size.y - 80.);
            }
            for label in ["Save", "Open Simulation", "Finish Sketch"] {
                assert!(
                    !controls.contains_key(label),
                    "{label} competes with {confirm}"
                );
            }
            construction::cancel(&mut editor);
            assert_eq!(editor.document().unwrap().digest(), original);
        }
    }
}
