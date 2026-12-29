//! Lucide artwork and matching physical shape symbols, cached per display density and painted with shared semantic colors.
use bevy_egui::egui::{self, Color32, Pos2};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Document(crate::source::Kind),
    Plus,
    Rename,
    Duplicate,
    Tags,
    PanelLeft,
    PanelRight,
    Home,
    PopOut,
    Dock,
    Back,
    Forward,
    Star,
    Close,
    Search,
    More,
    Error,
    FileCode,
    Collapse,
    Clear,
    Delete,
    Hardware,
    Info,
    Warning,
    Check,
    Folder,
    Scene,
    System,
    Box,
    Solid,
    Sphere,
    Cylinder,
    Battery,
    Driver,
    Host,
    Joint,
    Save,
    Undo,
    Redo,
    Select,
    Design,
    Transform,
    View,
    Grid,
    List,
    Move,
    Rotate,
    Connect,
    Grab,
    Experiment,
    Play,
    Pause,
    Step,
    Realtime,
    Fast,
    Reset,
    Stop,
    Focus,
    Locate,
    PointDistance,
    Clearance,
    Material,
    Section,
    Maximize,
    Light,
    Settings,
    Navigation,
    Trackpad,
    Mouse,
    Imu,
    ContactSensor,
    ChargePort,
    Actuation,
    Encoder,
    Brake,
    JointRotational,
    JointLinear,
    JointFixed,
}
impl Icon {
    pub const fn definition(kind: crate::source::Kind) -> Self {
        Self::Document(kind)
    }

    pub(crate) fn glyph(kind: crate::source::Kind) -> Self {
        use crate::source::Kind;
        match kind {
            Kind::Component => Self::Box,
            Kind::System => Self::System,
            Kind::Scene => Self::Scene,
            Kind::Scenario => Self::Experiment,
            Kind::Behavior => Self::FileCode,
        }
    }

    pub fn capability(element: &str) -> Self {
        match element {
            "battery" => Self::Battery,
            "computing" => Self::Host,
            "charge_port" => Self::ChargePort,
            "contact_sensor" | "range_sensor" | "camera" => Self::ContactSensor,
            "imu" => Self::Imu,
            "light" => Self::Light,
            "actuation" | "vacuum" => Self::Actuation,
            "encoder" => Self::Encoder,
            "brake" => Self::Brake,
            _ => Self::Box,
        }
    }
    pub fn joint(kind: crate::source::JointKind) -> Self {
        match kind {
            crate::source::JointKind::Rotational => Self::JointRotational,
            crate::source::JointKind::Linear => Self::JointLinear,
            crate::source::JointKind::Fixed => Self::JointFixed,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Document(kind) => Self::glyph(kind).name(),
            Self::Plus => "plus",
            Self::More => "ellipsis-vertical",
            Self::Locate => "locate-fixed",
            Self::Rename => "file-cog",
            Self::Duplicate => "layers",
            Self::Tags => "library",
            Self::PanelLeft => "panel-left",
            Self::PanelRight => "panel-right",
            Self::Home => "workshop-home",
            Self::PopOut => "workshop-pop-out",
            Self::Dock => "workshop-dock",
            Self::Back => "arrow-left",
            Self::Forward => "arrow-right",
            Self::Star => "star",
            Self::Close => "x",
            Self::Search => "search",
            Self::Error => "circle-x",
            Self::FileCode => "file-code",
            Self::Collapse => "list-collapse",
            Self::Clear => "eraser",
            Self::Delete => "trash-2",
            Self::Hardware => "cpu",
            Self::Info => "info",
            Self::Warning => "triangle-alert",
            Self::Check => "check",
            Self::Folder => "folder",
            Self::Scene => "globe",
            Self::System => "blocks",
            Self::Box => "box",
            Self::Solid => "box",
            Self::Sphere => "workshop-sphere",
            Self::Cylinder => "workshop-cylinder",
            Self::Battery => "workshop-battery",
            Self::Driver => "workflow",
            Self::Host => "cpu",
            Self::Joint => "axis-3d",
            Self::Save => "save",
            Self::Undo => "undo-2",
            Self::Redo => "redo-2",
            Self::Select => "mouse-pointer-2",
            Self::Design => "workshop-design",
            Self::Transform => "axis-3d",
            Self::View => "eye",
            Self::Grid => "grid-2x2",
            Self::List => "list-tree",
            Self::Move => "move",
            Self::Rotate => "rotate-3d",
            Self::Connect => "plug",
            Self::Grab => "magnet",
            Self::Experiment => "flask-conical",
            Self::Play => "play",
            Self::Pause => "pause",
            Self::Step => "step-forward",
            Self::Realtime => "workshop-realtime",
            Self::Fast => "workshop-fast",
            Self::Reset => "rotate-ccw",
            Self::Stop => "x",
            Self::Focus => "scan",
            Self::PointDistance => "workshop-point-distance",
            Self::Clearance => "workshop-clearance",
            Self::Material => "workshop-material",
            Self::Section => "workshop-section",
            Self::Maximize => "maximize",
            Self::Light => "sun",
            Self::Settings => "sliders-horizontal",
            Self::Navigation => "workshop-navigation",
            Self::Trackpad => "workshop-trackpad",
            Self::Mouse => "workshop-mouse",
            Self::Imu => "workshop-imu",
            Self::ContactSensor => "workshop-contact-sensor",
            Self::ChargePort => "workshop-charge-port",
            Self::Actuation => "workshop-actuation",
            Self::Encoder => "workshop-encoder",
            Self::Brake => "workshop-brake",
            Self::JointRotational => "workshop-joint-rotational",
            Self::JointLinear => "workshop-joint-linear",
            Self::JointFixed => "workshop-joint-fixed",
        }
    }
    fn svg(self) -> &'static [u8] {
        match self {
            Self::Document(kind) => Self::glyph(kind).svg(),
            Self::Locate => include_bytes!("../../assets/lucide/locate-fixed.svg"),
            Self::More => include_bytes!("../../assets/lucide/ellipsis-vertical.svg"),
            Self::Plus => include_bytes!("../../assets/lucide/plus.svg"),
            Self::Rename => include_bytes!("../../assets/lucide/file-cog.svg"),
            Self::Duplicate => include_bytes!("../../assets/lucide/layers.svg"),
            Self::Tags => include_bytes!("../../assets/lucide/library.svg"),
            Self::PanelLeft => include_bytes!("../../assets/lucide/panel-left.svg"),
            Self::PanelRight => include_bytes!("../../assets/lucide/panel-right.svg"),
            Self::Home => include_bytes!("../../assets/workshop-home.svg"),
            Self::PopOut => include_bytes!("../../assets/workshop-pop-out.svg"),
            Self::Dock => include_bytes!("../../assets/workshop-dock.svg"),
            Self::Back => include_bytes!("../../assets/lucide/arrow-left.svg"),
            Self::Forward => include_bytes!("../../assets/lucide/arrow-right.svg"),
            Self::Star => include_bytes!("../../assets/lucide/star.svg"),
            Self::Close => include_bytes!("../../assets/lucide/x.svg"),
            Self::Search => include_bytes!("../../assets/lucide/search.svg"),
            Self::Error => include_bytes!("../../assets/lucide/circle-x.svg"),
            Self::FileCode => include_bytes!("../../assets/lucide/file-code.svg"),
            Self::Collapse => include_bytes!("../../assets/lucide/list-collapse.svg"),
            Self::Clear => include_bytes!("../../assets/lucide/eraser.svg"),
            Self::Delete => include_bytes!("../../assets/lucide/trash-2.svg"),
            Self::Hardware => include_bytes!("../../assets/lucide/cpu.svg"),
            Self::Info => include_bytes!("../../assets/lucide/info.svg"),
            Self::Warning => include_bytes!("../../assets/lucide/triangle-alert.svg"),
            Self::Check => include_bytes!("../../assets/lucide/check.svg"),
            Self::Folder => include_bytes!("../../assets/lucide/folder.svg"),
            Self::Scene => include_bytes!("../../assets/lucide/globe.svg"),
            Self::System => include_bytes!("../../assets/lucide/blocks.svg"),
            Self::Box => include_bytes!("../../assets/lucide/box.svg"),
            Self::Solid => include_bytes!("../../assets/lucide/box.svg"),
            Self::Sphere => include_bytes!("../../assets/workshop-sphere.svg"),
            Self::Cylinder => include_bytes!("../../assets/workshop-cylinder.svg"),
            Self::Battery => include_bytes!("../../assets/workshop-battery.svg"),
            Self::Driver => include_bytes!("../../assets/lucide/workflow.svg"),
            Self::Host => include_bytes!("../../assets/lucide/cpu.svg"),
            Self::Joint => include_bytes!("../../assets/lucide/axis-3d.svg"),
            Self::Save => include_bytes!("../../assets/lucide/save.svg"),
            Self::Undo => include_bytes!("../../assets/lucide/undo-2.svg"),
            Self::Redo => include_bytes!("../../assets/lucide/redo-2.svg"),
            Self::Select => include_bytes!("../../assets/lucide/mouse-pointer-2.svg"),
            Self::Design => include_bytes!("../../assets/workshop-design.svg"),
            Self::Transform => include_bytes!("../../assets/lucide/axis-3d.svg"),
            Self::View => include_bytes!("../../assets/lucide/eye.svg"),
            Self::Grid => include_bytes!("../../assets/lucide/grid-2x2.svg"),
            Self::List => include_bytes!("../../assets/lucide/list-tree.svg"),
            Self::Move => include_bytes!("../../assets/lucide/move.svg"),
            Self::Rotate => include_bytes!("../../assets/lucide/rotate-3d.svg"),
            Self::Connect => include_bytes!("../../assets/lucide/plug.svg"),
            Self::Grab => include_bytes!("../../assets/lucide/magnet.svg"),
            Self::Experiment => include_bytes!("../../assets/lucide/flask-conical.svg"),
            Self::Play => include_bytes!("../../assets/lucide/play.svg"),
            Self::Pause => include_bytes!("../../assets/lucide/pause.svg"),
            Self::Step => include_bytes!("../../assets/lucide/step-forward.svg"),
            Self::Realtime => include_bytes!("../../assets/workshop-realtime.svg"),
            Self::Fast => include_bytes!("../../assets/workshop-fast.svg"),
            Self::Reset => include_bytes!("../../assets/lucide/rotate-ccw.svg"),
            Self::Stop => include_bytes!("../../assets/lucide/x.svg"),
            Self::Focus => include_bytes!("../../assets/lucide/scan.svg"),
            Self::PointDistance => include_bytes!("../../assets/workshop-point-distance.svg"),
            Self::Clearance => include_bytes!("../../assets/workshop-clearance.svg"),
            Self::Material => include_bytes!("../../assets/workshop-material.svg"),
            Self::Section => include_bytes!("../../assets/workshop-section.svg"),
            Self::Maximize => include_bytes!("../../assets/lucide/maximize.svg"),
            Self::Light => include_bytes!("../../assets/lucide/sun.svg"),
            Self::Settings => include_bytes!("../../assets/lucide/sliders-horizontal.svg"),
            Self::Navigation => include_bytes!("../../assets/workshop-navigation.svg"),
            Self::Trackpad => include_bytes!("../../assets/workshop-trackpad.svg"),
            Self::Mouse => include_bytes!("../../assets/workshop-mouse.svg"),
            Self::Imu => include_bytes!("../../assets/workshop-imu.svg"),
            Self::ContactSensor => include_bytes!("../../assets/workshop-contact-sensor.svg"),
            Self::ChargePort => include_bytes!("../../assets/workshop-charge-port.svg"),
            Self::Actuation => include_bytes!("../../assets/workshop-actuation.svg"),
            Self::Encoder => include_bytes!("../../assets/workshop-encoder.svg"),
            Self::Brake => include_bytes!("../../assets/workshop-brake.svg"),
            Self::JointRotational => include_bytes!("../../assets/workshop-joint-rotational.svg"),
            Self::JointLinear => include_bytes!("../../assets/workshop-joint-linear.svg"),
            Self::JointFixed => include_bytes!("../../assets/workshop-joint-fixed.svg"),
        }
    }
}
fn raster(icon: Icon, pixels: u32) -> egui::ColorImage {
    // Lucide uses currentColor. Render a white mask, then apply the shared UI color at paint time.
    let svg = std::str::from_utf8(icon.svg())
        .expect("bundled official SVG is UTF-8")
        .replace("currentColor", "#ffffff");
    egui_extras::image::load_svg_bytes_with_size(
        svg.as_bytes(),
        egui::SizeHint::Height(pixels),
        &Default::default(),
    )
    .expect("bundled official SVG renders")
}
pub fn paint(p: &egui::Painter, center: Pos2, icon: Icon, color: Color32) {
    paint_sized(p, center, icon, color, 16.);
}
pub(crate) fn paint_sized(p: &egui::Painter, center: Pos2, icon: Icon, color: Color32, size: f32) {
    use super::theme;
    // Reuse the glyph texture while keeping document identity independent of selection.
    let (icon, color) = match icon {
        Icon::Document(kind) => (
            Icon::glyph(kind),
            if color == theme::DISABLED.color() {
                color
            } else {
                theme::document(kind).color()
            },
        ),
        _ => (icon, color),
    };
    let pixels = (size * p.ctx().pixels_per_point()).ceil().clamp(20., 160.) as u32;
    let id = egui::Id::new(("official-icon-texture", icon, pixels));
    let texture = p
        .ctx()
        .data_mut(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let texture = p.ctx().load_texture(
                format!("Official {} @ {}px", icon.name(), pixels),
                raster(icon, pixels),
                egui::TextureOptions::LINEAR,
            );
            p.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    p.image(
        texture.id(),
        egui::Rect::from_center_size(center, egui::Vec2::splat(size)),
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        color,
    );
}
