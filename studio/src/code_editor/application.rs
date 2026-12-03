//! Desktop-owned application names and icons. No artwork is inferred from an app name.
use super::*;

#[derive(Clone)]
pub(super) struct Identity {
    path: PathBuf,
    pub name: String,
    icon: Option<egui::ColorImage>,
}
impl Identity {
    pub fn artwork(&self, ctx: &egui::Context) -> widgets::choice_card::Artwork {
        let Some(icon) = &self.icon else {
            return widgets::choice_card::Artwork::None;
        };
        let id = egui::Id::new(("native-application-icon", &self.path));
        let texture = ctx
            .data_mut(|d| d.get_temp::<egui::TextureHandle>(id))
            .unwrap_or_else(|| {
                let texture =
                    ctx.load_texture(&self.name, icon.clone(), egui::TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
                texture
            });
        widgets::choice_card::Artwork::Texture(texture)
    }
}
pub(super) fn read(path: &Path) -> Result<Identity, String> {
    let mut identity = Identity {
        path: path.to_path_buf(),
        name: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        icon: None,
    };
    #[cfg(target_os = "macos")]
    {
        // Use the same native application service as discovery. Arguments are
        // supplied separately; application paths never become JavaScript code.
        let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
        let icon_path = directory.path().join("icon.png");
        let output = Command::new("/usr/bin/osascript")
            .args([
                "-l",
                "JavaScript",
                "-e",
                include_str!("application.jxa"),
                "--",
            ])
            .arg(path)
            .arg(&icon_path)
            .output()
            .map_err(|e| e.to_string())?;
        if output.status.success() {
            #[derive(Deserialize)]
            struct Metadata {
                name: String,
                icon: bool,
            }
            if let Ok(metadata) = serde_json::from_slice::<Metadata>(&output.stdout) {
                if !metadata.name.trim().is_empty() {
                    identity.name = metadata.name;
                }
                if metadata.icon
                    && let Ok(image) = image::open(icon_path)
                {
                    let image = image.thumbnail(128, 128).to_rgba8();
                    identity.icon = Some(egui::ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.as_raw(),
                    ));
                }
            }
        }
    }
    Ok(identity)
}

#[derive(Default)]
struct Cached {
    job: Option<crate::preparation::Job<Identity>>,
    identity: Option<Identity>,
}
pub(super) fn cached(ctx: &egui::Context, path: &Path) -> Option<Identity> {
    let key = egui::Id::new(("application-presentation", path));
    let entry = ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with::<std::sync::Arc<std::sync::Mutex<Cached>>>(key, || {
            let path = path.to_path_buf();
            std::sync::Arc::new(std::sync::Mutex::new(Cached {
                job: Some(crate::preparation::Job::spawn(move |_| read(&path))),
                identity: None,
            }))
        })
        .clone()
    });
    let mut entry = entry.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(result) = entry.job.as_mut().and_then(crate::preparation::Job::poll) {
        entry.job = None;
        entry.identity = result.ok();
    }
    if entry.job.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(80));
    }
    entry.identity.clone()
}
pub(super) fn summary(
    ui: &mut egui::Ui,
    config: Option<&Configuration>,
    fallback: Icon,
) -> egui::Response {
    let identity = config.and_then(|c| cached(ui.ctx(), c.path()));
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(24., 24.), egui::Sense::hover());
        if let Some(identity) = &identity
            && let widgets::choice_card::Artwork::Texture(texture) = identity.artwork(ui.ctx())
        {
            let size = texture.size_vec2();
            let size = size * (24. / size.max_elem());
            ui.painter().image(
                texture.id(),
                egui::Rect::from_center_size(rect.center(), size),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        } else {
            crate::ui::icons::paint(
                ui.painter(),
                rect.center(),
                fallback,
                theme::SECONDARY.color(),
            );
        }
        let name = identity
            .map(|i| i.name)
            .or_else(|| config.map(Configuration::label))
            .unwrap_or_else(|| "Not selected".into());
        ui.label(name)
    })
    .inner
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    #[test]
    fn application_identity_uses_bundle_display_name_and_native_icon() {
        let directory = tempfile::tempdir().unwrap();
        let app = directory.path().join("Different filename.app");
        std::fs::create_dir_all(app.join("Contents")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleDisplayName</key><string>Review IDE</string><key>CFBundleIdentifier</key><string>dev.phoxal.review.identity</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>"#).unwrap();
        let identity = read(&app).unwrap();
        assert_eq!(identity.name, "Review IDE");
        assert!(identity.icon.is_some());
    }
}
