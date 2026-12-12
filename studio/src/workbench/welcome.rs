//! Welcome composition only. Existing document, picker and source owners execute all actions.
mod library;
mod tags;
use super::*;
use crate::ui::{
    typography,
    widgets::{button, surface::Surface},
};
use crate::{
    preparation::Job,
    state::{WorkMetadata, WorkSort},
};
use library::{Picker, Task};
use phoxal_tooling::project::{self, Project};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Default)]
pub(crate) struct State {
    definition_menu_open: bool,
    search: String,
    availability: Availability,
    list_view: bool,
    entries: BTreeMap<PathBuf, Entry>,
    selected: Option<PathBuf>,
    sort: WorkSort,
    metadata: BTreeMap<PathBuf, WorkMetadata>,
    tag_catalog: BTreeMap<String, crate::state::TagDefinition>,
    picker: Option<(Picker, Job<Option<PathBuf>>)>,
    scan: Option<Job<library::Scan>>,
    found: Option<library::Scan>,
    task: Option<Task>,
    publishing: Option<Job<PathBuf>>,
    notice: Option<String>,
    preview: Option<(PathBuf, FileStamp, crate::library_ui::preview::Preview)>,
    card_previews: BTreeMap<PathBuf, (FileStamp, crate::library_ui::preview::Preview)>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Availability {
    #[default]
    All,
    Available,
    Missing,
}

impl Availability {
    fn includes(self, entry: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Available => entry.available,
            Self::Missing => !entry.available,
        }
    }
}

type FileStamp = (SystemTime, u64);

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    Some((metadata.modified().ok()?, metadata.len()))
}

#[derive(Clone, PartialEq, Eq)]
struct EntryStamp {
    source: Option<FileStamp>,
    manifest: Option<(PathBuf, FileStamp)>,
}

impl EntryStamp {
    fn read(path: &Path) -> Self {
        let source = file_stamp(path);
        let manifest = source.and_then(|_| {
            let path = project::directory(path)?.join(project::MANIFEST);
            let stamp = file_stamp(&path)?;
            Some((path, stamp))
        });
        Self { source, manifest }
    }
}

#[derive(Clone)]
struct Entry {
    stamp: EntryStamp,
    initial: Option<(PathBuf, FileStamp)>,
    project_folder: Option<PathBuf>,
    title: String,
    kind: Option<Kind>,
    available: bool,
}
impl Entry {
    fn for_project(project: &Project, path: &Path, stamp: EntryStamp) -> Option<Self> {
        let initial_stamp = file_stamp(&project.entry)?;
        let initial = crate::resolution::read_source(&project.entry).ok()?;
        Some(Self {
            stamp,
            initial: (project.entry != path).then(|| (project.entry.clone(), initial_stamp)),
            project_folder: project.manifest.parent().map(Path::to_path_buf),
            title: project.name.clone(),
            kind: Some(initial.kind()),
            available: true,
        })
    }

    fn read(path: &Path, stamp: EntryStamp) -> Self {
        // Read authored metadata only. Welcome never loads dependencies or starts execution.
        let document = stamp
            .source
            .filter(|(_, bytes)| *bytes <= 4 * 1024 * 1024)
            .and_then(|_| std::fs::read_to_string(path).ok())
            .and_then(|source| crate::source::SourceDocument::parse(&source).ok());
        let title = document
            .as_ref()
            .map(|d| d.header().name.clone())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| {
                path.parent()
                    .and_then(Path::file_name)
                    .unwrap_or_default()
                    .to_string_lossy()
                    .replace(['_', '-'], " ")
            });
        Self {
            available: stamp.source.is_some(),
            stamp,
            initial: None,
            project_folder: None,
            title,
            kind: document.map(|d| d.kind()),
        }
    }

    fn changed(&self, stamp: &EntryStamp) -> bool {
        self.stamp != *stamp
            || self
                .initial
                .as_ref()
                .is_some_and(|(path, previous)| file_stamp(path) != Some(*previous))
    }
}
#[derive(Debug, PartialEq)]
enum Action {
    Create(Kind),
    Open,
    BrowseLibrary,
    Scan,
    Settings,
    Sort,
    Rename(PathBuf),
    Duplicate(PathBuf),
    Reveal(PathBuf),
    Tags(PathBuf),
    Favorite(PathBuf),
    Locate(PathBuf),
    RemoveMissing,
    Recent(PathBuf),
    Forget(PathBuf),
}
fn kind_label(kind: Option<Kind>) -> &'static str {
    kind.map_or("Document", Kind::label)
}
fn kind_icon(kind: Option<Kind>) -> Icon {
    kind.map_or(Icon::FileCode, Icon::definition)
}
fn subtitle(path: &Path, entry: &Entry) -> String {
    if entry.available && crate::app::is_untitled_entry(path) {
        return "Local draft · Choose a location on first save".into();
    }
    let folder = entry
        .project_folder
        .as_deref()
        .or_else(|| path.parent())
        .unwrap_or(path);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let folder = home
        .as_ref()
        .and_then(|home| folder.strip_prefix(home).ok())
        .map(|relative| format!("~/{}", relative.display()))
        .unwrap_or_else(|| folder.display().to_string());
    if entry.available {
        folder
    } else {
        format!("Missing · {folder}")
    }
}

pub(super) fn show(root: &mut egui::Ui, editor: &mut Editor) {
    let mut state = std::mem::take(&mut editor.welcome);
    state.sort = editor.preferences.work_sort;
    state.metadata = editor.preferences.work_metadata.clone();
    state.tag_catalog = editor.preferences.tag_catalog.clone();
    library::poll(&mut state, editor);
    let mut action = None;
    // macOS owns this in its native application menu; other desktops retain an application menu.
    #[cfg(not(target_os = "macos"))]
    egui::Panel::top("welcome-application-menu").show(root, |ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Phoxal", |ui| {
                if ui.button("Settings…").clicked() {
                    editor.settings = true;
                    ui.close();
                }
            });
        });
    });
    egui::CentralPanel::default()
        .frame(Surface::Canvas.frame())
        .show(root, |ui| {
            editor.canvas = ui.available_rect_before_wrap();
            widgets::surface::backdrop(ui, editor.canvas);
            // An opaque UI surface covers the unused 3D world without altering camera preferences.
            ui.add_enabled_ui(
                editor.picker.is_none() && editor.new_root.is_none() && !state.busy(),
                |ui| {
                    action = content(
                        ui,
                        &mut state,
                        &editor.preferences.recents,
                        editor.preferences.show_recents,
                    );
                },
            );
        });
    library::dialogs(root.ctx(), &mut state, editor);
    if let Some(action) = action {
        library::act(action, &mut state, editor);
    }
    editor.welcome = state;
}
pub(super) fn native_dialogs(ctx: &egui::Context, editor: &mut Editor) {
    let mut state = std::mem::take(&mut editor.welcome);
    library::dialogs(ctx, &mut state, editor);
    editor.welcome = state;
}
pub(super) fn cancel_native_dialog(editor: &mut Editor, id: &str) {
    match id {
        "work-task" => editor.welcome.task = None,
        "work-discoveries" => editor.welcome.found = None,
        "work-progress" => editor.welcome.scan = None,
        _ => (),
    }
}
impl State {
    pub(crate) fn busy(&self) -> bool {
        self.picker.is_some()
            || self.scan.is_some()
            || self.found.is_some()
            || self.task.is_some()
            || self.publishing.is_some()
    }
}

fn navigation_group(ui: &mut egui::Ui, sidebar: bool, contents: impl FnOnce(&mut egui::Ui)) {
    if sidebar {
        ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), contents);
    } else {
        ui.horizontal_wrapped(contents);
    }
}

fn navigation(ui: &mut egui::Ui, state: &mut State, sidebar: bool) -> Option<Action> {
    let mut action = None;
    crate::ui::brand(ui);
    ui.add_space(18.);
    ui.spacing_mut().item_spacing.y = 10.;
    navigation_group(ui, sidebar, |ui| {
        if button::icon_action(
            ui,
            Icon::Folder,
            "Open Document…",
            button::Action::Ordinary,
            true,
        )
        .on_hover_text("Choose an existing Project or standalone Phoxal file.")
        .clicked()
        {
            action = Some(Action::Open);
        }
    });
    ui.add_space(8.);
    ui.separator();
    ui.add_space(8.);
    navigation_group(ui, sidebar, |ui| {
        let create = button::dropdown_action(
            ui,
            Icon::Plus,
            "New Document…",
            button::Action::Toolbar,
            true,
        )
        .on_hover_text("Start a new document.");
        ui.ctx().accesskit_node_builder(create.id, |node| {
            node.set_has_popup(egui::accesskit::HasPopup::Menu);
        });
        widgets::submenu::popup_open(&create, &mut state.definition_menu_open, |ui| {
            ui.set_width(300.);
            for (kind, description) in [
                (Kind::System, "Compose a System"),
                (Kind::Component, "Build a physical mechanism"),
                (Kind::Scene, "Create an environment"),
                (Kind::Scenario, "Set up a simulation or repeatable test"),
                (Kind::Behavior, "Author reusable Rust behavior"),
            ] {
                if button::menu_item(ui, kind_icon(Some(kind)), kind.label(), description).clicked()
                {
                    action = Some(Action::Create(kind));
                    ui.close();
                }
            }
        });
        if sidebar
            && button::icon_action(
                ui,
                Icon::Experiment,
                "New Scenario",
                button::Action::Toolbar,
                true,
            )
            .on_hover_text("Start a simulation setup on default ground.")
            .clicked()
        {
            action = Some(Action::Create(Kind::Scenario));
        }
        for (label, icon, help, next) in [
            (
                "Find in Folder…",
                Icon::Search,
                "Find Projects and standalone files to add to Recents.",
                Action::Scan,
            ),
            (
                "Browse Library…",
                Icon::Folder,
                "Explore reusable definitions and examples.",
                Action::BrowseLibrary,
            ),
        ] {
            if button::icon_action(ui, icon, label, button::Action::Toolbar, true)
                .on_hover_text(help)
                .clicked()
            {
                action = Some(next);
            }
        }
    });
    if sidebar {
        let control_height = ui.spacing().interact_size.y.max(theme::CONTROL_HEIGHT);
        ui.add_space((ui.available_height() - control_height).max(10.));
    } else {
        ui.add_space(10.);
    }
    navigation_group(ui, sidebar, |ui| {
        if button::icon_action(
            ui,
            Icon::Settings,
            "Settings",
            button::Action::Toolbar,
            true,
        )
        .clicked()
        {
            action = Some(Action::Settings);
        }
    });
    action
}

fn content(
    ui: &mut egui::Ui,
    state: &mut State,
    paths: &[PathBuf],
    show_recents: bool,
) -> Option<Action> {
    let mut action = if ui.available_width() >= 720. {
        egui::Panel::left("welcome-navigation")
            .exact_size(224.)
            .resizable(false)
            .frame(Surface::Chrome.frame().inner_margin(16.))
            .show(ui, |ui| navigation(ui, state, true))
            .inner
    } else {
        let action = Surface::Chrome
            .frame()
            .inner_margin(12.)
            .show(ui, |ui| navigation(ui, state, false))
            .inner;
        ui.add_space(4.);
        action
    };
    let available = ui.available_rect_before_wrap();
    let margin = if available.width() < 600. { 16. } else { 28. };
    let width = (available.width() - 2. * margin).max(0.);
    let body_rect = egui::Rect::from_min_max(
        available.min + egui::vec2(margin, 20.),
        available.max - egui::vec2(margin, 16.),
    );
    let mut body = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body_rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    let ui = &mut body;
    ui.set_width(width);
    ui.label(egui::RichText::new("Home").font(typography::semibold(typography::PAGE_TITLE)));
    if !show_recents {
        return action;
    }
    if paths.is_empty() {
        ui.add_space(8.);
        ui.weak("Opened documents appear here.");
        return action;
    }
    ui.add_space(12.);
    let recents = paths;
    let paths = ordered(state, paths);
    let query = state.search.trim().to_lowercase();
    if query.is_empty()
        && state.availability != Availability::Missing
        && ui.available_width() >= 525.
        && ui.available_height() >= 355.
    {
        let featured = recents
            .iter()
            .find(|path| {
                let entry = &state.entries[*path];
                entry.available
                    && state
                        .metadata
                        .get(*path)
                        .and_then(WorkMetadata::last_opened)
                        .is_some()
            })
            .or_else(|| recents.iter().find(|path| state.entries[*path].available));
        if let Some(path) = featured
            && let Some(open) = featured_document(ui, state, path)
        {
            action = Some(open);
        }
    }
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Recent documents").font(typography::semibold(17.)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (icon, label) = if state.list_view {
                (Icon::Grid, "Show cards")
            } else {
                (Icon::List, "Show list")
            };
            if button::toolbar_icon(ui, icon, label, label, None, true).clicked() {
                state.list_view = !state.list_view;
            }
        });
    });
    ui.add_space(4.);
    ui.horizontal(|ui| {
        let search_width = (ui.available_width() - 182. - ui.spacing().item_spacing.x).max(80.);
        ui.allocate_ui_with_layout(
            egui::vec2(search_width, theme::CONTROL_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                widgets::text_field::search(
                    ui,
                    &mut state.search,
                    "Find documents",
                    "Find documents by name, folder or tag",
                );
            },
        );
        ui.label("Sort");
        let before = state.sort;
        egui::ComboBox::from_id_salt("work-sort")
            .width(136.)
            .selected_text(state.sort.label())
            .show_ui(ui, |ui| {
                for value in [
                    WorkSort::LastOpened,
                    WorkSort::LastEdited,
                    WorkSort::Name,
                    WorkSort::Type,
                    WorkSort::Location,
                ] {
                    ui.selectable_value(&mut state.sort, value, value.label());
                }
            })
            .response
            .widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "Sort recent work")
            });
        if before != state.sort {
            action = Some(Action::Sort);
        }
    });
    ui.add_space(12.);
    if let Some(notice) = &state.notice {
        ui.label(egui::RichText::new(notice).color(theme::SECONDARY.color()));
    }
    let query = state.search.trim().to_lowercase();
    let missing_count = paths
        .iter()
        .filter(|path| !state.entries[*path].available)
        .count();
    let before = state.availability;
    ui.horizontal(|ui| {
        let filters = [
            Availability::All,
            Availability::Available,
            Availability::Missing,
        ];
        let missing = format!("Missing ({missing_count})");
        let labels = [
            ("All", "All"),
            ("Available", "Available"),
            (&missing, &missing),
        ];
        let selected = filters
            .iter()
            .position(|filter| *filter == state.availability)
            .unwrap();
        if let Some(index) =
            widgets::tabs::inline(ui, ui.id().with("availability"), selected, &labels)
        {
            state.availability = filters[index];
        }
        if state.availability == Availability::Missing && missing_count > 0 && query.is_empty() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let menu = overflow(ui, "Missing item actions");
                widgets::submenu::popup(&menu, |ui| {
                    ui.set_width(320.);
                    let noun = if missing_count == 1 {
                        "entry"
                    } else {
                        "entries"
                    };
                    if widgets::submenu::command(
                        ui,
                        Icon::Close,
                        &format!("Remove {missing_count} missing {noun} from Recents…"),
                        "",
                        true,
                        "",
                    ) {
                        action = Some(Action::RemoveMissing);
                        ui.close();
                    }
                });
            });
        }
    });
    let matches: Vec<_> = paths
        .iter()
        .filter(|path| {
            state.availability.includes(&state.entries[*path])
                && (query.is_empty() || matches_query(state, path, &query))
        })
        .collect();
    if !state.list_view {
        let eligible: Vec<_> = matches
            .iter()
            .filter_map(|path| {
                let entry = &state.entries[*path];
                entry.kind.filter(|kind| *kind != Kind::Behavior)?;
                Some((*path, entry.stamp.source?))
            })
            .take(12)
            .collect();
        state
            .card_previews
            .retain(|path, preview| eligible.contains(&(path, preview.0)));
        for (path, (_, preview)) in &mut state.card_previews {
            preview.update(ui.ctx(), path);
        }
        let busy = state
            .preview
            .as_ref()
            .is_some_and(|(_, _, preview)| preview.pending())
            || state
                .card_previews
                .values()
                .any(|(_, preview)| preview.pending());
        if !busy
            && let Some((path, stamp)) = eligible.into_iter().find(|(path, _)| {
                !state.card_previews.contains_key(*path)
                    && state
                        .preview
                        .as_ref()
                        .is_none_or(|(featured, _, _)| featured != *path)
            })
        {
            let mut preview = crate::library_ui::preview::Preview::default();
            preview.update(ui.ctx(), path);
            state.card_previews.insert(path.clone(), (stamp, preview));
        }
    }
    ui.add_space(8.);
    if !state
        .selected
        .as_ref()
        .is_some_and(|path| matches.contains(&path) && state.entries[path].available)
    {
        state.selected = matches
            .iter()
            .copied()
            .find(|path| state.entries[*path].available)
            .cloned();
    }
    let list_height = ui.available_height().max(40.);
    let mut list = egui::ScrollArea::vertical()
        .id_salt("welcome-recents")
        .max_height(list_height)
        .min_scrolled_height(0.)
        .auto_shrink([false, false]);
    if before != state.availability {
        list = list.vertical_scroll_offset(0.);
    }
    list.show(ui, |ui| {
        let columns = if state.list_view || state.availability == Availability::Missing {
            1
        } else {
            ((ui.available_width() + 10.) / 285.).floor().clamp(1., 3.) as usize
        };
        let gap = 10.;
        let tile_width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
        let mut document = |ui: &mut egui::Ui, path: &PathBuf| {
            let entry = &state.entries[path];
            let duplicate = matches
                .iter()
                .filter(|other| state.entries[**other].title == entry.title)
                .take(2)
                .count()
                > 1;
            let kind = kind_label(entry.kind);
            ui.push_id(path, |ui| {
                let meta = state.metadata.get(path).cloned().unwrap_or_default();
                let title = if meta.favorite {
                    format!("★ {}", entry.title)
                } else {
                    entry.title.clone()
                };
                let location = if columns > 1 && entry.available && !duplicate {
                    kind.to_owned()
                } else {
                    subtitle(path, entry)
                };
                let source_kind = if entry.project_folder.is_some() {
                    format!("{kind} Project")
                } else {
                    kind.to_owned()
                };
                let detail = meta.opened_date().map_or_else(
                    || source_kind.clone(),
                    |date| format!("{source_kind} · Last opened {date}"),
                );
                let tags: Vec<_> = meta
                    .tags
                    .iter()
                    .filter_map(|name| {
                        state
                            .tag_catalog
                            .get(name)
                            .map(|definition| widgets::tag::Tag {
                                name,
                                color: definition.color,
                            })
                    })
                    .collect();
                let gap = ui.spacing().item_spacing.x;
                let actions_width = button::action_size(ui, "…").x
                    + if entry.available {
                        0.
                    } else {
                        button::action_size(ui, "Locate…").x + gap
                    };
                let inset = 12.;
                let response = button::selected_item(
                    ui,
                    kind_icon(entry.kind),
                    &title,
                    &location,
                    kind,
                    button::ItemState {
                        available: entry.available,
                        selected: state.selected.as_ref() == Some(path),
                        tags: &tags,
                        detail: (columns == 1).then_some(detail.as_str()),
                        height: 72.,
                        trailing_width: actions_width + inset,
                    },
                )
                .on_hover_text(path.display().to_string());
                if !state.list_view && ui.is_rect_visible(response.rect) {
                    let featured = state
                        .preview
                        .as_ref()
                        .filter(|(source, _, _)| source == path)
                        .map(|(_, _, preview)| preview);
                    let card = state.card_previews.get(path).map(|(_, preview)| preview);
                    if let Some(texture) = featured.or(card).and_then(|preview| preview.texture()) {
                        let rect = egui::Rect::from_center_size(
                            egui::pos2(response.rect.left() + 30., response.rect.center().y),
                            egui::vec2(38., 38.),
                        );
                        ui.painter().image(
                            texture,
                            rect,
                            egui::Rect::from_x_y_ranges(0.23..=0.77, 0.02..=0.98),
                            egui::Color32::WHITE,
                        );
                    }
                }
                if entry.available
                    && (response.clicked()
                        || !egui::Popup::is_any_open(ui.ctx())
                            && response.has_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    state.selected = Some(path.clone());
                    action = Some(Action::Recent(
                        entry.project_folder.as_ref().unwrap_or(path).to_owned(),
                    ));
                }
                let mut controls = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(egui::Rect::from_min_max(
                            egui::pos2(
                                response.rect.right() - inset - actions_width,
                                response.rect.top(),
                            ),
                            response.rect.right_bottom() - egui::vec2(inset, 0.),
                        ))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                if !entry.available
                    && widgets::action(&mut controls, "Locate…", widgets::Action::Ordinary, true)
                        .on_hover_text(format!("Choose a new location for {}", entry.title))
                        .clicked()
                {
                    action = Some(Action::Locate(path.clone()));
                }
                let menu = overflow(&mut controls, &format!("Actions for {}", entry.title));
                let mut commands = |ui: &mut egui::Ui| {
                    ui.set_min_width(180.);
                    action = document_actions(ui, path, entry, meta.favorite).or(action.take());
                };
                widgets::submenu::popup(&menu, &mut commands);
                response.context_menu(commands);
            });
        };
        for row in matches.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for path in row {
                    ui.allocate_ui_with_layout(
                        egui::vec2(tile_width, 72.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(tile_width);
                            document(ui, path);
                        },
                    );
                }
            });
            ui.add_space(6.);
        }
        if matches.is_empty() {
            Surface::Card.show(ui, |ui| {
                ui.set_width((width - 40.).max(0.));
                ui.label(
                    egui::RichText::new(if !query.is_empty() {
                        "No matching documents"
                    } else if state.availability == Availability::Missing {
                        "No missing items"
                    } else {
                        "No available items"
                    })
                    .font(typography::semibold(15.)),
                );
                if !query.is_empty()
                    && widgets::action(ui, "Clear search", widgets::Action::Ordinary, true)
                        .clicked()
                {
                    state.search.clear();
                }
            });
        }
    });
    action
}

fn featured_document(ui: &mut egui::Ui, state: &mut State, path: &Path) -> Option<Action> {
    let entry = state.entries.get(path)?;
    let source = entry.initial.as_ref().map_or(path, |(initial, _)| initial);
    let stamp = file_stamp(source)?;
    if state
        .preview
        .as_ref()
        .is_none_or(|(cached, previous, _)| cached != source || *previous != stamp)
    {
        state.preview = Some((source.to_path_buf(), stamp, Default::default()));
    }
    let (_, _, preview) = state.preview.as_mut()?;
    let opened = Surface::Card
        .frame()
        .inner_margin(16.)
        .show(ui, |ui| {
            let width = ui.available_width();
            let art_width = (width * 0.48).clamp(210., 416.);
            let height = art_width * 0.56;
            let text_width = (width - art_width - 20.).max(0.);
            ui.spacing_mut().item_spacing.x = 20.;
            ui.horizontal(|ui| {
                let opened = ui
                    .allocate_ui_with_layout(
                        egui::vec2(text_width, height),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.vertical(|ui| {
                                ui.set_width(text_width);
                                ui.add_space(((height - 110.) * 0.5).max(0.));
                                ui.colored_label(
                                    entry.kind.map_or(theme::SECONDARY, theme::document).color(),
                                    kind_label(entry.kind),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&entry.title)
                                            .font(typography::semibold(24.)),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&entry.title);
                                ui.add_space(6.);
                                button::icon_action(
                                    ui,
                                    Icon::Forward,
                                    "Resume",
                                    button::Action::Primary,
                                    true,
                                )
                                .on_hover_text(format!("Open {}", entry.title))
                                .clicked()
                            })
                            .inner
                        },
                    )
                    .inner;
                ui.allocate_ui_with_layout(
                    egui::vec2(art_width, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(art_width);
                        preview.show_home(ui, source, kind_icon(entry.kind));
                    },
                );
                opened
            })
            .inner
        })
        .inner;
    ui.add_space(14.);
    opened.then(|| Action::Recent(path.to_path_buf()))
}

fn overflow(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let menu = widgets::action(ui, "…", widgets::Action::Toolbar, true).on_hover_text(label);
    menu.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    ui.ctx().accesskit_node_builder(menu.id, |node| {
        node.set_has_popup(egui::accesskit::HasPopup::Menu);
    });
    menu
}

fn matches_query(state: &State, path: &Path, query: &str) -> bool {
    state.entries.get(path).is_some_and(|entry| {
        format!(
            "{} {} {} {}",
            entry.title,
            path.display(),
            kind_label(entry.kind),
            state
                .metadata
                .get(path)
                .map(|m| m.tags.join(" "))
                .unwrap_or_default()
        )
        .to_lowercase()
        .contains(query)
    })
}

fn ordered(state: &mut State, paths: &[PathBuf]) -> Vec<PathBuf> {
    state.entries.retain(|path, _| paths.contains(path));
    for path in paths {
        let stamp = EntryStamp::read(path);
        if state
            .entries
            .get(path)
            .is_none_or(|entry| entry.changed(&stamp))
        {
            state.entries.insert(path.clone(), Entry::read(path, stamp));
        }
    }
    let mut result = paths.to_vec();
    result.sort_by(|a, b| {
        let pinned = |path: &PathBuf| state.metadata.get(path).is_some_and(|m| m.favorite);
        let opened = |path: &PathBuf| state.metadata.get(path).and_then(WorkMetadata::last_opened);
        pinned(b).cmp(&pinned(a)).then_with(|| match state.sort {
            WorkSort::LastOpened => opened(b).cmp(&opened(a)),
            WorkSort::LastEdited => state.entries[b]
                .stamp
                .source
                .map(|s| s.0)
                .cmp(&state.entries[a].stamp.source.map(|s| s.0)),
            WorkSort::Name => state.entries[a]
                .title
                .to_lowercase()
                .cmp(&state.entries[b].title.to_lowercase()),
            WorkSort::Type => {
                kind_label(state.entries[a].kind).cmp(kind_label(state.entries[b].kind))
            }
            WorkSort::Location => a.cmp(b),
        })
    });
    result
}
fn document_actions(
    ui: &mut egui::Ui,
    path: &Path,
    entry: &Entry,
    favorite: bool,
) -> Option<Action> {
    let mut result = None;
    let mut command = |label, icon, action| {
        if widgets::submenu::command(ui, icon, label, "", true, "") {
            result = Some(action);
            ui.close();
        }
    };
    if let Some(folder) = &entry.project_folder {
        command(
            "Reveal Folder",
            Icon::Folder,
            Action::Reveal(folder.clone()),
        );
    } else if entry.available {
        command("Rename…", Icon::Rename, Action::Rename(path.to_owned()));
        command(
            "Duplicate…",
            Icon::Duplicate,
            Action::Duplicate(path.to_owned()),
        );
    }
    command("Tags…", Icon::Tags, Action::Tags(path.to_owned()));
    let pin = match (entry.project_folder.is_some(), favorite) {
        (true, true) => "Unpin Project",
        (true, false) => "Pin Project",
        (false, true) => "Unfavorite",
        (false, false) => "Favorite",
    };
    command(pin, Icon::Star, Action::Favorite(path.to_owned()));
    command(
        "Remove from Recents",
        Icon::Close,
        Action::Forget(path.to_owned()),
    );
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.xml");
        std::fs::write(&path, r#"<scene schema="1" uid="uid://borkpyxqfjc3jlsgajq6vn3744" name="A very long authored robot review name"><environment gravity="0 0 -9.80665" step_ns="2000000" seed="17" ground="true"/></scene>"#).unwrap();
        (directory, path)
    }
    #[test]
    fn welcome_metadata_is_inert_and_missing_recents_remain_visible() {
        let (_directory, path) = fixture();
        let bytes = std::fs::read(&path).unwrap();
        let entry = Entry::read(&path, EntryStamp::read(&path));
        assert_eq!(entry.kind, Some(Kind::Scene));
        assert_eq!(entry.title, "A very long authored robot review name");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        let missing = path.with_file_name("missing.xml");
        let entry = Entry::read(&missing, EntryStamp::read(&missing));
        assert!(!entry.available);
        assert!(subtitle(&missing, &entry).starts_with("Missing · "));
        assert!(!path.parent().unwrap().join(".phoxal").exists());
    }
    #[test]
    fn welcome_search_and_actions_fit_desktop_and_narrow_layouts() {
        let (_directory, path) = fixture();
        for (width, height) in [(1440., 900.), (1280., 720.), (800., 600.), (480., 640.)] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let mut state = State::default();
            let mut draw = |query: &str| {
                state.search = query.into();
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, height),
                        )),
                        ..Default::default()
                    },
                    |root| {
                        egui::CentralPanel::default().show(root, |ui| {
                            assert!(
                                content(ui, &mut state, std::slice::from_ref(&path), true)
                                    .is_none()
                            );
                            assert_eq!(
                                state.selected.as_ref(),
                                (query == "robot").then_some(&path)
                            );
                        });
                    },
                );
                let nodes = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .clone();
                output.drop_without_applying_deltas();
                nodes
            };
            let _ = draw("robot");
            let nodes = draw("robot");
            let navigation = [
                "Open Document…",
                "New Document…",
                "Find in Folder…",
                "Browse Library…",
                "Settings",
            ];
            let mut sidebar_bounds = None;
            for label in navigation.into_iter().chain([
                "Find documents",
                "A very long authored robot review name · Scene",
            ]) {
                let node = &nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(label))
                    .unwrap_or_else(|| panic!("{width}: missing {label}"))
                    .1;
                let rect = node.bounds().unwrap();
                assert!(
                    rect.x0 >= 0.
                        && rect.x1 <= f64::from(width)
                        && rect.y0 >= 0.
                        && rect.y1 <= f64::from(height),
                    "{width}: {label} at {rect:?}"
                );
                if width >= 720. && navigation.contains(&label) {
                    let bounds = (rect.x0, rect.x1);
                    assert!(rect.x1 - rect.x0 >= 190., "{label}: {rect:?}");
                    assert_eq!(*sidebar_bounds.get_or_insert(bounds), bounds, "{label}");
                }
            }
            let search = nodes
                .iter()
                .find(|(_, n)| n.label() == Some("Find documents"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            let sort = nodes
                .iter()
                .find(|(_, n)| n.label() == Some("Sort recent work"))
                .unwrap()
                .1
                .bounds()
                .unwrap();
            assert!(
                sort.x0 > search.x1 && (sort.y0 - search.y0).abs() < 4.,
                "{width}: sort stays right of search: {search:?}, {sort:?}"
            );
            let nodes = draw("no matching name");
            assert!(
                !nodes
                    .iter()
                    .any(|(_, n)| n.label()
                        == Some("A very long authored robot review name · Scene"))
            );
            assert!(
                nodes
                    .iter()
                    .any(|(_, n)| n.value() == Some("No matching documents")
                        || n.label() == Some("No matching documents"))
            );
        }
    }
    #[test]
    fn welcome_selected_actions_remain_reachable_at_desktop_and_narrow_widths() {
        let (_directory, path) = fixture();
        for (width, height) in [(1440., 900.), (1280., 720.), (800., 600.), (480., 640.)] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let mut state = State {
                selected: Some(path.clone()),
                ..Default::default()
            };
            let mut draw = |events| {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, height),
                        )),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |root| {
                        egui::CentralPanel::default().show(root, |ui| {
                            content(ui, &mut state, std::slice::from_ref(&path), true);
                        });
                    },
                );
                let nodes = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .clone();
                output.drop_without_applying_deltas();
                nodes
            };
            draw(vec![]);
            let nodes = draw(vec![]);
            let rect = |nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label| {
                nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .unwrap_or_else(|| panic!("{width}: missing {label}"))
                    .1
                    .bounds()
                    .unwrap()
            };
            let within_window = |label, bounds: egui::accesskit::Rect| {
                assert!(
                    bounds.x0 >= 0.
                        && bounds.x1 <= f64::from(width)
                        && bounds.y0 >= 0.
                        && bounds.y1 <= f64::from(height),
                    "{width}: {label} has bounds {bounds:?}"
                );
            };
            for label in [
                "Settings",
                "Find in Folder…",
                "A very long authored robot review name · Scene",
            ] {
                within_window(label, rect(&nodes, label));
            }
            assert!(
                !nodes
                    .iter()
                    .any(|(_, node)| node.label() == Some("Rename…"))
            );
            let menu = rect(&nodes, "Actions for A very long authored robot review name");
            let point = egui::pos2(
                ((menu.x0 + menu.x1) / 2.) as f32,
                ((menu.y0 + menu.y1) / 2.) as f32,
            );
            for pressed in [true, false] {
                draw(vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: Default::default(),
                    },
                ]);
            }
            let nodes = draw(vec![]);
            for label in [
                "Rename…",
                "Duplicate…",
                "Tags…",
                "Favorite",
                "Remove from Recents",
            ] {
                within_window(label, rect(&nodes, label));
            }
        }
    }
    #[test]
    fn welcome_pointer_actions_reach_the_chosen_owner() {
        let (_directory, path) = fixture();
        let ctx = egui::Context::default();
        crate::ui::install(&ctx);
        ctx.enable_accesskit();
        let mut state = State::default();
        let mut draw = |events| {
            let mut action = None;
            let output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 900.),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |root| {
                    egui::CentralPanel::default().show(root, |ui| {
                        action = content(ui, &mut state, std::slice::from_ref(&path), true);
                    });
                },
            );
            let nodes = output
                .platform_output
                .accesskit_update
                .as_ref()
                .unwrap()
                .nodes
                .clone();
            output.drop_without_applying_deltas();
            (action, nodes)
        };
        let position =
            |nodes: &Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>, label, right_edge| {
                let rect = nodes
                    .iter()
                    .find(|(_, n)| {
                        matches!(
                            n.role(),
                            egui::accesskit::Role::Button | egui::accesskit::Role::MenuItem
                        ) && n.label() == Some(label)
                    })
                    .unwrap_or_else(|| panic!("Missing {label}"))
                    .1
                    .bounds()
                    .unwrap();
                egui::pos2(
                    if right_edge {
                        rect.x1 - 4.
                    } else {
                        (rect.x0 + rect.x1) / 2.
                    } as f32,
                    ((rect.y0 + rect.y1) / 2.) as f32,
                )
            };
        let pointer = |pos, pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        };
        draw(vec![]);
        for (label, action) in [
            ("Open Document…", Action::Open),
            ("Find in Folder…", Action::Scan),
            ("Browse Library…", Action::BrowseLibrary),
            ("Settings", Action::Settings),
        ] {
            let nodes = draw(vec![]).1;
            let at = position(&nodes, label, true);
            draw(pointer(at, true));
            assert_eq!(draw(pointer(at, false)).0, Some(action));
        }
        for (label, kind) in [
            ("Component", Kind::Component),
            ("Scene", Kind::Scene),
            ("Scenario", Kind::Scenario),
        ] {
            let nodes = draw(vec![]).1;
            let at = position(&nodes, "New Document…", true);
            draw(pointer(at, true));
            draw(pointer(at, false));
            let nodes = draw(vec![]).1;
            let at = position(&nodes, label, false);
            draw(pointer(at, true));
            assert_eq!(draw(pointer(at, false)).0, Some(Action::Create(kind)));
        }
        let nodes = draw(vec![]).1;
        assert!(!egui::Popup::is_any_open(&ctx));
        let at = position(
            &nodes,
            "A very long authored robot review name · Scene",
            false,
        );
        assert!(draw(pointer(at, true)).0.is_none());
        assert_eq!(draw(pointer(at, false)).0, Some(Action::Recent(path)));
    }
    #[test]
    fn welcome_scrolling_moves_only_recent_entries() {
        let (directory, template) = fixture();
        let source = std::fs::read_to_string(&template).unwrap();
        let paths: Vec<_> = (0..20)
            .map(|index| {
                let path = directory.path().join(format!("scene{index}.xml"));
                std::fs::write(
                    &path,
                    source.replace(
                        "A very long authored robot review name",
                        &format!("Review {index}"),
                    ),
                )
                .unwrap();
                path
            })
            .collect();
        for size in [egui::vec2(1440., 900.), egui::vec2(800., 600.)] {
            let ctx = egui::Context::default();
            crate::ui::install(&ctx);
            ctx.enable_accesskit();
            let mut state = State::default();
            let mut draw = |events| {
                let output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        focused: true,
                        events,
                        time: Some(ctx.input(|i| i.time) + 0.1),
                        ..Default::default()
                    },
                    |root| {
                        egui::CentralPanel::default().show(root, |ui| {
                            content(ui, &mut state, &paths, true);
                        });
                    },
                );
                let nodes = output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                    .clone();
                output.drop_without_applying_deltas();
                nodes
            };
            let bounds = |nodes: &Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>, label| {
                nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(label) || n.value() == Some(label))
                    .unwrap_or_else(|| panic!("Missing {label}"))
                    .1
                    .bounds()
                    .unwrap()
            };
            draw(vec![]);
            let before = draw(vec![]);
            let search = bounds(&before, "Find documents");
            let first = bounds(&before, "Review 0 · Scene");
            let at = egui::pos2((first.x0 + 20.) as f32, (first.y0 + 20.) as f32);
            draw(vec![
                egui::Event::PointerMoved(at),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0., -800.),
                    modifiers: Default::default(),
                },
            ]);
            let after = draw(vec![]);
            assert_eq!(
                bounds(&after, "New Document…"),
                bounds(&before, "New Document…")
            );
            assert_eq!(bounds(&after, "Find documents"), search);
            assert!(bounds(&after, "Review 0 · Scene").y0 < first.y0 - 100.);
            let scrollbar = after
                .iter()
                .find(|(_, n)| n.role() == egui::accesskit::Role::ScrollBar)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            assert!(scrollbar.y0 >= search.y1 && scrollbar.y1 <= f64::from(size.y));
            assert!(after.iter().any(|(_, n)| n.label() == Some("Settings")));
        }
    }
}
