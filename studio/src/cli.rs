//! Rendering-free commands over the same source and execution owners as the desktop.
mod build;
#[cfg(unix)]
mod cad_import;
#[cfg(unix)]
mod hardware_commands;
mod library;
mod progress;
mod project;
mod test_artifacts;

use self::library::LibraryCommand;
#[cfg(unix)]
use self::project::BehaviorCommand;
use self::project::{ComponentCommand, ProjectCommand, SystemCommand};
use crate::powered::HostMode;
use crate::powered::build::{CargoBuilds, workspace};
use clap::{Parser, Subcommand};
use std::{io::Write as _, path::PathBuf, process::ExitCode};

const DEFAULT_LIBRARY_REPOSITORY: &str = crate::library_cargo::REPOSITORY;

#[derive(Parser)]
#[command(
    version,
    about = "Author Components and Systems, validate Phoxal source, and simulate Scenes and Scenarios",
    after_help = "Run phoxal-studio <command> --help for options. Commands run without opening a Studio window.",
    args_conflicts_with_subcommands = true
)]
struct Args {
    /// Project, definition XML, or directory to open in the workbench.
    root: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Discover reusable definitions and install complete tagged Library snapshots.
    Library {
        #[command(subcommand)]
        command: LibraryCommand,
    },
    /// Create, inspect, edit, or validate a Project and its owned definitions.
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Create a named ZIP from a saved Project and existing sealed artifacts.
    Release {
        #[command(subcommand)]
        command: ReleaseCommand,
    },
    /// Create or list authored Components in a Project.
    Component {
        #[command(subcommand)]
        command: ComponentCommand,
    },
    /// Inspect or validate the System owned by a Project.
    System {
        #[command(subcommand)]
        command: SystemCommand,
    },
    /// Inspect authored Development Host requirements, bindings, and saved package evidence.
    Host {
        #[command(subcommand)]
        command: HostCommand,
    },
    /// Inspect settings on a reusable Behavior.
    #[cfg(unix)]
    Behavior {
        #[command(subcommand)]
        command: BehaviorCommand,
    },
    /// Inspect attachment fit, exchange exact CAD, and prepare Solids for manufacturing.
    Cad {
        #[command(subcommand)]
        command: CadCommand,
    },
    /// Prepare and install the Ubuntu runtime and Cargo builder for Linux VM Hosts.
    #[command(hide = true)]
    SetupLinuxVm {
        /// Reuse a local copy of the pinned Ubuntu ARM64 cloud image.
        #[arg(long, value_name = "IMG")]
        ubuntu_image: Option<PathBuf>,
        /// Prepare the Raspberry Pi 2B cross-builder and download its pinned inputs.
        #[arg(long)]
        raspberry_pi: bool,
        /// Use a local directory of pinned Raspberry Pi 2B inputs instead of downloading them.
        #[arg(long, value_name = "DIR")]
        raspberry_pi_assets: Option<PathBuf>,
        /// Prepare both the Raspberry Pi 2B cross-builder and its isolated ARM32 runtime.
        #[arg(long)]
        raspberry_pi_runtime: bool,
    },
    #[command(hide = true)]
    BundleLinuxVmTools {
        contents: PathBuf,
        #[arg(long)]
        signing_identity: Option<String>,
    },
    #[command(hide = true)]
    SdkSource,
    /// Validate saved source and references without compiling or simulating.
    Validate {
        root: PathBuf,
        /// Recover an interrupted package save before validation.
        #[arg(long)]
        recover: bool,
        /// Require one physical Host for each Component Driver with hardware requirements.
        #[arg(long)]
        physical: bool,
    },
    /// Check Rust programs or the physical Drivers assigned by a source composition.
    Check {
        /// Component, System, Behavior or Scenario source, or the authored driver/Cargo.toml.
        source: PathBuf,
        /// Select a Driver workspace implementation to check (default: api).
        #[arg(long, value_enum)]
        driver_mode: Option<workspace::Mode>,
        /// Check for a managed Rust target (default: aarch64-unknown-linux-gnu).
        #[arg(long)]
        target: Option<String>,
        /// Check original hardware packages for the Rust targets of their resolved Hosts.
        /// Report declared runtime APT requirements for each Linux System's hardware software.
        #[arg(long, conflicts_with_all = ["driver_mode", "target"])]
        physical: bool,
    },
    /// Compile one saved System and export its application and Cargo lockfile.
    Build {
        /// Saved System XML or a Project with its own System.
        source: PathBuf,
        /// New directory for the executable, Cargo.lock, and build manifest.
        #[arg(long)]
        output: PathBuf,
        /// Logical simulation step in nanoseconds. Match the Scene that will run this build.
        #[arg(long, default_value_t = crate::source::Environment::DEFAULT_SCENE_STEP_NS)]
        step_ns: u64,
        /// Seal the managed Linux Build or hardware candidate against the saved Project.
        #[arg(long)]
        release_ready: bool,
        /// Build a physical application for the System's selected Development Host.
        #[arg(long, conflicts_with = "step_ns")]
        physical: bool,
    },
    /// Simulate a saved Component, System, Scene, or Scenario for a fixed number of steps.
    Run {
        /// Saved source or Project. Components and Systems use temporary default ground.
        world: PathBuf,
        #[arg(long)]
        steps: u64,
        /// Include bounded recent Driver logs and port activity in the current JSON result.
        #[arg(long)]
        diagnostics: bool,
        /// Save the last fresh sample from an exact camera address, such as rover/camera/depth.
        #[arg(long, requires = "camera_output", value_name = "ADDRESS")]
        camera: Option<String>,
        /// New PNG file for the camera sample from the final simulation observation.
        #[arg(long, requires = "camera", value_name = "PNG")]
        camera_output: Option<PathBuf>,
    },
    /// Run independent authored Scenarios without a window or free-Run mutation.
    #[command(
        after_help = "The Scenario needs a saved Scene, a subject System, and a Rust test program. Inspect results in the JSON report even when the command exits unsuccessfully. Rerun a failed case with its reported seed and any gravity or friction overrides."
    )]
    Test {
        /// Saved Scenario XML, or a directory to search with --all.
        scenario: PathBuf,
        /// Find scenario.xml and named *.scenario.xml files under the given directory and run their tests.
        #[arg(long)]
        all: bool,
        /// Run these comma-separated seeds. Defaults to the Scene's saved seed.
        #[arg(long, value_delimiter = ',')]
        seed: Vec<u64>,
        /// Run each seed at each scale of the captured gravity vector.
        #[arg(long, value_delimiter = ',')]
        gravity_scale: Vec<f64>,
        /// Run each seed at each friction value on the captured built-in ground.
        #[arg(long, value_delimiter = ',')]
        ground_friction: Vec<f64>,
        /// Write the JSON report to this file. The parent directory must exist.
        #[arg(long)]
        report: PathBuf,
        /// Export the exact tested application, lockfile, and report to a new directory.
        #[arg(long, conflicts_with = "all")]
        artifacts: Option<PathBuf>,
        /// Seal managed Linux test artifacts for release creation.
        #[arg(long, requires = "artifacts")]
        release_ready: bool,
    },
    /// Discover Studio sessions, inspect or edit documents, and control live simulation.
    #[cfg(unix)]
    Studio {
        #[command(subcommand)]
        command: StudioCommand,
    },
    /// Save a model view through the Studio renderer.
    Viewport {
        #[command(subcommand)]
        command: ViewportCommand,
    },
}

#[derive(Subcommand)]
enum CadCommand {
    /// Review and import a GLB mesh or one STEP Solid into an editable Component.
    #[cfg(unix)]
    Import(cad_import::Import),
    /// Inspect editable Sketches or a Solid's geometry and appearance as JSON.
    #[cfg(unix)]
    Inspect {
        /// Component, assembly, or Project source.
        source: PathBuf,
        /// Exact Solid address, such as drive/adapter or adapter in its owning Component.
        #[arg(long)]
        solid: Option<String>,
    },
    /// Measure two exact Solid surface hits in the active definition's frame.
    #[command(
        after_help = r#"Use two Solid-local rays. For example, save this JSON and run cad measure system.xml --input rays.json.
{"from":{"solid":"left/plate","origin_m":[0,0,0.1],"direction":[0,0,-1]},"to":{"solid":"right/plate","origin_m":[0,0,0.1],"direction":[0,0,-1]}}
Set range_m to change the 10 m default. Returns both surface hits, the distance in metres, and the source revisions.

For a Solid from a separate saved Component or System, add from_reference or to_reference alongside the rays. For example:
"to_reference":{"source":"motor/system.xml","position_m":[0,0,0.06],"rotation_xyzw":[0,0,0,1]}
The source path is relative to the input JSON file. The pose places the reference root in the active definition's frame. References are read only."#
    )]
    Measure {
        /// Component or System definition. An open Project supplies applied source drafts.
        source: PathBuf,
        /// JSON file with the from and to rays.
        #[arg(long)]
        input: PathBuf,
    },
    /// Capture an exact planar face as a custom Sketch plane in the active definition's frame.
    #[command(
        after_help = r#"Save this JSON and run cad plane component.xml --input face.json.
{"face":{"solid":"plate","origin_m":[0,0,0.1],"direction":[0,0,-1]}}

For a face on a separate saved Component or System, add this property alongside face:
"reference":{"source":"motor/system.xml","position_m":[0,0,0.06],"rotation_xyzw":[0,0,0,1]}
Use the reference's Solid address in face.solid. The source path is relative to the input JSON file.
The face ray uses Solid-local metres and axes. The reported plane can be passed directly to upsert_cad_sketch."#
    )]
    Plane {
        /// Component or System definition. An open Project supplies applied source drafts.
        source: PathBuf,
        /// JSON file with a face ray and optional saved reference placement.
        #[arg(long)]
        input: PathBuf,
    },
    /// Check exact minimum clearance, contact, or interference between two Solids.
    #[command(
        after_help = "Use complete Solid addresses, for example cad clearance system.xml --between chassis/deck motor/housing. Reports root-frame witnesses or overlap volume from exact CAD geometry or primitives. An open Project supplies applied source drafts."
    )]
    Clearance {
        /// Component or System definition.
        source: PathBuf,
        /// Two distinct Solid addresses in the selected definition.
        #[arg(long, num_args = 2, value_names = ["FIRST", "SECOND"])]
        between: Vec<String>,
    },
    /// Measure gaps, contact, and overlap at saved System attachment endpoints.
    #[command(
        after_help = "STEP pairs use CAD surfaces and common volume. Other pairs use collision shapes. Measurements use the root System frame. Each result includes the saved parent_offset and attached_offset relative to the endpoints.\n\nTo repair an editable connection, use set_attachment_offsets in a grouped project apply batch. Edit the definition that owns the connection and use its local attachment ID. Omit an offset to keep it. The parent stays fixed and the attached group moves."
    )]
    AttachmentFit {
        /// Saved System definition.
        source: PathBuf,
        /// Inspect one attachment by its full occurrence path and ID.
        #[arg(long)]
        attachment: Option<String>,
    },
    /// Export a STEP assembly or one Solid as STEP, STL, or 3MF.
    #[command(
        after_help = "Export a placed assembly with phoxal-studio cad export system.xml --output assembly.step.\n\nExport one closed Solid for manufacturing with phoxal-studio cad export system.xml --solid drive/adapter --output adapter.3mf. STL and 3MF use millimetres and place the lower bounds at the print origin."
    )]
    Export {
        /// Component or System XML.
        source: PathBuf,
        /// Write a new .step, .stp, .stl, or .3mf file.
        #[arg(long)]
        output: PathBuf,
        /// Select a Solid by occurrence path and ID. Required for .stl and .3mf.
        #[arg(long)]
        solid: Option<String>,
    },
    /// Resolve an exact face, edge, bore opening, or authored CAD reference from a Solid-local ray.
    Pick {
        /// Component or System XML.
        source: PathBuf,
        /// Select a Solid by occurrence path and ID.
        #[arg(long)]
        solid: String,
        /// Target geometry to query.
        #[arg(long, value_enum, default_value = "face")]
        kind: crate::assets::step::PickKind,
        /// Ray origin in Solid-local metres.
        #[arg(long, num_args = 3, allow_negative_numbers = true, required = true)]
        origin: Vec<f64>,
        /// Ray direction in Solid-local XYZ.
        #[arg(long, num_args = 3, allow_negative_numbers = true, required = true)]
        direction: Vec<f64>,
        /// Maximum ray length in metres.
        #[arg(long, default_value_t = 10.)]
        range: f64,
        /// Edge and bore snap distance in metres.
        #[arg(long, default_value_t = 0.001)]
        tolerance: f64,
    },
    /// Check a retained CAD Box face and a Solid-local anchor against saved geometry.
    ResolveStockFace {
        /// Component or System XML.
        source: PathBuf,
        /// Select a Solid by occurrence path and ID.
        #[arg(long)]
        solid: String,
        /// Base feature ID returned by a stock-face pick.
        #[arg(long)]
        base: String,
        /// Signed axis of the stock face, such as +Z or -X.
        #[arg(long, allow_hyphen_values = true)]
        side: String,
        /// Coordinates in metres along the other two axes, in X/Y/Z order.
        #[arg(long, num_args = 2, allow_negative_numbers = true, required = true)]
        anchor: Vec<f64>,
    },
    /// Review an external STEP as the new CAD base of one Solid.
    #[command(
        after_help = "For example, run phoxal-studio cad replace components/mount/component.xml --solid adapter --with revised.step. Run without --accept to compare the old and new local dimensions and review the new frame. Repeat with the returned review token to write the saved package. If the source is open, use Replace geometry in the Solid properties."
    )]
    Replace {
        /// XML file of the integrated Component that owns the Solid.
        source: PathBuf,
        /// Local Solid ID in this definition.
        #[arg(long)]
        solid: String,
        /// External .step or .stp in the Solid's local frame.
        #[arg(long = "with")]
        step: PathBuf,
        /// Accept the reviewed STEP and source revision by token.
        #[arg(long)]
        accept: Option<String>,
    },
}

#[cfg(unix)]
#[derive(Subcommand)]
enum StudioCommand {
    /// List saved Project roots currently open in Studio as JSON.
    List,
    /// Inspect the open document or, when Studio is closed, its saved revision.
    Inspect {
        #[command(flatten)]
        target: StudioTarget,
    },
    /// Apply a validated edit batch to an open or saved Phoxal document.
    #[command(
        after_help = r#"Pass a JSON file with an edits array. Supported operations:
  {"op":"rename_definition","name":"New name"}
  {"op":"rename_solid","id":"wheel","name":"Rear wheel"}
  {"op":"set_solid_appearance","id":"cap","appearance":{"kind":"surface_color","rgba_srgb":[0.92,0.70,0.03,1.0]}}
  {"op":"set_scene_physics","solver":"high","step_ns":2000000}
  {"op":"move_scene_occurrence","id":"rover","position_m":[0,0,0.3],"rotation_xyzw":[0,0,0,1]}
  {"op":"set_behavior_setting","occurrence":"drive","setting":"trim","value":0}
  {"op":"bind_behavior_setting","occurrence":"drive","setting":"wheel_radius","source":{"kind":"cylinder_radius","solid":"left.solid:wheel"}}

For rename_solid, pass the owning integrated Component's XML with --project and use the local Solid ID.
For Solid appearance, use the local Solid ID and the appearance object reported by cad inspect --solid.
For Scene physics, target the Scene XML. Set the solver to standard or high and give the step in nanoseconds.
Move applies to free Scene occurrences, with an absolute position in metres and a unit quaternion.
Behavior setting operations target the owning System. Inspect its settings with behavior settings inspect.
Binding sources are cad_parameter (solid, parameter), cylinder_radius (solid, optional region), origin_distance (a, b), and cylinder_center_distance (a, a_region, b, b_region).
Run cad inspect SYSTEM --solid COMPONENT/SOLID for the exact collision cylinder names to use as regions.
Get the selected document's revision from studio inspect using the same target.
An open Studio session applies the batch as one Undo action. Use Save to write its XML.
With Studio closed, the command writes the XML through the package save transaction.
Use --dry-run to validate and report a candidate revision without writing or recording Undo."#
    )]
    Edit {
        /// Revision reported by studio inspect.
        #[arg(long)]
        if_revision: String,
        /// JSON file containing the edit batch.
        #[arg(long)]
        input: PathBuf,
        /// Validate and report the candidate revision without applying the edits.
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        target: StudioTarget,
    },
    /// Inspect and control free simulation in an open Studio session.
    #[command(
        after_help = "Get state_revision from studio run inspect and pass it as --if-state. Control replies confirm acceptance. Use inspect to follow pending actions and preparation."
    )]
    Run {
        #[command(subcommand)]
        command: StudioRunCommand,
    },
}

#[cfg(unix)]
#[derive(Subcommand)]
enum StudioRunCommand {
    /// Read the Run identity, generation, status, and logical time as JSON.
    Inspect(StudioTarget),
    /// Read the latest published pose, signals, sensor reading or System power for one address.
    Observe {
        /// Exact System occurrence, Solid, Joint or capability address, such as rover/drive/shaft.
        #[arg(long)]
        target: String,
        #[command(flatten)]
        studio: StudioTarget,
    },
    /// Read recent Driver logs, Host faults and typed port traffic as JSON.
    Diagnostics {
        /// Exact Host identity, such as rover/board/execution.
        #[arg(long)]
        host: Option<String>,
        /// Include only transfers involving this exact port address, such as rover/drive/encoder.reading.
        #[arg(long)]
        port: Option<String>,
        /// Earliest simulation time in nanoseconds.
        #[arg(long, default_value_t = 0)]
        from_ns: u64,
        /// Latest simulation time in nanoseconds.
        #[arg(long, default_value_t = u64::MAX)]
        to_ns: u64,
        /// Maximum number of recent matching entries, returned in chronological order.
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u16).range(1..=100))]
        limit: u16,
        #[command(flatten)]
        studio: StudioTarget,
    },
    /// Export the latest published simulated camera frame.
    Camera {
        #[command(subcommand)]
        command: RunCameraCommand,
    },
    /// Send or read typed public Controller ports in a running free Scene.
    #[command(
        after_help = "Use system ports to discover the saved public addresses and payload types. Prefix the Controller port with its Scene System occurrence, for example rover.drive. Get --if-state from studio run inspect. Send returns a staging receipt and the command's logical expiry."
    )]
    Port {
        #[command(subcommand)]
        command: RunPortCommand,
    },
    /// Start free simulation in Studio. A saved design opens on Default ground.
    Start(RunTarget),
    /// Pause a running simulation.
    Pause(RunTarget),
    /// Continue a paused simulation.
    Resume(RunTarget),
    /// Advance a paused simulation by one logical step.
    Step(RunTarget),
    /// Reset the captured world to time zero and retire the previous generation.
    Reset(RunTarget),
    /// Stop free simulation or cancel its preparation.
    Stop(RunTarget),
}

#[cfg(unix)]
#[derive(Subcommand)]
enum RunPortCommand {
    /// Stage a typed JSON command on a public Controller input.
    Send {
        /// Controller address relative to the Scene, such as rover.drive.
        port: String,
        /// JSON payload file matching the Rust type of the selected port.
        #[arg(long)]
        input: PathBuf,
        /// Logical lifetime. Choose a value from 1 to 1000 ms, longer than the Scene step.
        #[arg(long)]
        valid_for_ms: u64,
        /// Use the port's continuous command delivery mode.
        #[arg(long)]
        continuous: bool,
        #[command(flatten)]
        run: RunTarget,
    },
    /// Read the latest public State, or take the next unread public Event.
    Read {
        /// Controller address relative to the Scene, such as rover.odometry.
        port: String,
        /// Read one Event instead of sampling State.
        #[arg(long)]
        event: bool,
        #[command(flatten)]
        run: RunTarget,
    },
}

#[cfg(unix)]
impl RunPortCommand {
    fn execute(self) -> Result<(), String> {
        use crate::powered::live::{Call, Operation};
        let (target, action, run) = match self {
            Self::Send {
                port,
                input,
                valid_for_ms,
                continuous,
                run,
            } => {
                let payload = crate::file_io::read(&input, phoxal::port::MAX_PACKET_BYTES)
                    .map_err(|error| format!("{}: {error}", input.display()))?;
                let payload = serde_json::from_slice(&payload)
                    .map_err(|error| format!("{}: {error}", input.display()))?;
                (
                    port,
                    Operation::Send {
                        payload,
                        valid_for_ms,
                        continuous,
                    },
                    run,
                )
            }
            Self::Read { port, event, run } => (port, Operation::Read { event }, run),
        };
        crate::studio_session::public_port(
            Call { target, action },
            run.if_state,
            run.target.project.as_deref(),
            run.target.session.as_deref(),
        )
    }
}

#[cfg(unix)]
#[derive(Subcommand)]
enum RunCameraCommand {
    /// Save an RGB or depth frame as a PNG and report its sensor timing and intrinsics.
    Capture {
        /// Exact camera capability address, such as rover/camera/rgb.
        #[arg(long)]
        sensor: String,
        /// Path to a new PNG file.
        #[arg(long)]
        output: PathBuf,
        #[command(flatten)]
        studio: StudioTarget,
    },
}

#[cfg(unix)]
#[derive(clap::Args)]
struct RunTarget {
    /// Current state_revision from studio run inspect.
    #[arg(long)]
    if_state: String,
    #[command(flatten)]
    target: StudioTarget,
}

#[cfg(unix)]
impl StudioRunCommand {
    fn execute(self) -> Result<(), String> {
        use crate::studio_session::{RunAction, RunQuery, observe, run};
        let (action, args) = match self {
            Self::Inspect(target) => {
                return run(None, target.project.as_deref(), target.session.as_deref());
            }
            Self::Observe { target, studio } => {
                return observe(
                    RunQuery::Observe { target },
                    None,
                    studio.project.as_deref(),
                    studio.session.as_deref(),
                );
            }
            Self::Diagnostics {
                host,
                port,
                from_ns,
                to_ns,
                limit,
                studio,
            } => {
                return observe(
                    RunQuery::Diagnostics {
                        host,
                        port,
                        from_ns,
                        to_ns,
                        limit,
                    },
                    None,
                    studio.project.as_deref(),
                    studio.session.as_deref(),
                );
            }
            Self::Camera {
                command:
                    RunCameraCommand::Capture {
                        sensor,
                        output,
                        studio,
                    },
            } => {
                return observe(
                    RunQuery::Camera { sensor },
                    Some(&output),
                    studio.project.as_deref(),
                    studio.session.as_deref(),
                );
            }
            Self::Port { command } => return command.execute(),
            Self::Start(args) => (RunAction::Start, args),
            Self::Pause(args) => (RunAction::Pause, args),
            Self::Resume(args) => (RunAction::Resume, args),
            Self::Step(args) => (RunAction::Step, args),
            Self::Reset(args) => (RunAction::Reset, args),
            Self::Stop(args) => (RunAction::Stop, args),
        };
        run(
            Some((action, args.if_state)),
            args.target.project.as_deref(),
            args.target.session.as_deref(),
        )
    }
}

#[derive(Subcommand)]
enum ViewportCommand {
    /// Render a saved definition without opening a Studio window.
    #[command(
        after_help = "To section from a Solid's flat face, use --section-face drive/plate --section-origin 0 0 0.1 --section-direction 0 0 -1. The ray is in Solid-local coordinates. Use a negative --section-offset-mm to move into an outward-facing surface."
    )]
    Render {
        /// Saved Component, System, Scene, Scenario, or Project.
        source: PathBuf,
        /// Path to a new PNG file.
        #[arg(long)]
        output: PathBuf,
        /// Standard camera direction.
        #[arg(long, value_enum, default_value = "isometric")]
        view: crate::viewport::independent::Preset,
        /// Frame this case-sensitive Solid or occurrence path.
        #[arg(long = "target")]
        focus: Option<String>,
        /// Show only the target geometry.
        #[arg(long, requires = "focus")]
        isolate: bool,
        /// Add analysis to the independent view.
        #[arg(long, value_enum)]
        overlay: Option<crate::viewport::independent::Overlay>,
        /// Cut along this principal plane of the saved Component or System.
        #[arg(long, group = "section_datum", value_parser = ["xy", "xz", "yz"])]
        section: Option<String>,
        /// Cut from an exact CAD face on this Solid or occurrence path.
        #[arg(long, group = "section_datum", requires_all = ["section_origin", "section_direction"])]
        section_face: Option<String>,
        /// Face pick ray origin in Solid-local metres.
        #[arg(
            long,
            requires = "section_face",
            value_names = ["X", "Y", "Z"],
            num_args = 3,
            allow_negative_numbers = true
        )]
        section_origin: Vec<f64>,
        /// Face pick ray direction in Solid-local XYZ.
        #[arg(
            long,
            requires = "section_face",
            value_names = ["X", "Y", "Z"],
            num_args = 3,
            allow_negative_numbers = true
        )]
        section_direction: Vec<f64>,
        /// Move the section plane along its positive normal in millimetres.
        #[arg(long, requires = "section_datum", allow_negative_numbers = true)]
        section_offset_mm: Option<f64>,
        /// Show the opposite side of the same plane.
        #[arg(long, requires = "section_datum")]
        section_flip: bool,
    },
    /// Render a small model preview for the Library browser.
    #[command(hide = true)]
    Thumbnail {
        source: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        light: bool,
        #[arg(long)]
        progress: bool,
    },
    #[cfg(unix)]
    /// Save the current viewport or render an independent model view as a PNG.
    #[command(
        after_help = "Without --view, --target, or --overlay, captures the displayed viewport and its overlays. Independent views frame the displayed model or target at 1280 × 960 and leave the Studio view in place."
    )]
    Capture {
        /// Path to a new PNG file.
        #[arg(long)]
        output: PathBuf,
        /// Render a separate camera from this direction.
        #[arg(long, value_enum)]
        view: Option<crate::viewport::independent::Preset>,
        /// Frame this case-sensitive Solid or occurrence path, such as rover/left-wheel.
        #[arg(long = "target")]
        focus: Option<String>,
        /// Show only the target geometry in the independent view.
        #[arg(long, requires = "focus")]
        isolate: bool,
        /// Add the selected analysis overlay to an independent view.
        #[arg(long, value_enum)]
        overlay: Option<crate::viewport::independent::Overlay>,
        #[command(flatten)]
        target: StudioTarget,
    },
}

#[cfg(unix)]
#[derive(clap::Args)]
struct StudioTarget {
    /// Project directory or root XML. Defaults to the current working directory.
    #[arg(long)]
    project: Option<PathBuf>,
    /// Select an exact session ID reported by studio list.
    #[arg(long, conflicts_with = "project")]
    session: Option<String>,
}

pub(super) fn dispatch(open_workbench: fn(Option<PathBuf>) -> ExitCode) -> ExitCode {
    let args = Args::parse();
    let Some(command) = args.command else {
        return open_workbench(args.root);
    };
    match execute(command) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "{error}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Subcommand)]
enum HostCommand {
    /// Prepare, activate, observe, or stop a hardware test on an enrolled Host.
    #[cfg(unix)]
    Hardware {
        #[command(subcommand)]
        command: HostHardwareCommand,
    },
    /// List Development Host addresses found on the local network.
    #[cfg(unix)]
    Discover,
    /// Inspect a Development Host from an enrolled workstation.
    #[cfg(unix)]
    Status {
        /// Development Host IP address and service port.
        address: std::net::SocketAddr,
        /// The workstation's private enrollment directory for this Host.
        #[arg(long, value_name = "DIRECTORY")]
        enrollment: PathBuf,
    },
    /// Transfer a hardware build to its enrolled Development Host without starting it.
    #[cfg(unix)]
    Stage {
        /// Hardware artifact directory from `build --physical --output`.
        candidate: PathBuf,
        /// Development Host IP address and service port.
        address: std::net::SocketAddr,
        /// The workstation's private enrollment directory for this Host.
        #[arg(long, value_name = "DIRECTORY")]
        enrollment: PathBuf,
    },
    /// Check installed packages for a previously staged hardware build.
    #[cfg(unix)]
    CheckPackages {
        /// Hardware artifact directory from `build --physical --output`.
        candidate: PathBuf,
        /// Development Host IP address and service port.
        address: std::net::SocketAddr,
        /// The workstation's private enrollment directory for this Host.
        #[arg(long, value_name = "DIRECTORY")]
        enrollment: PathBuf,
    },
    /// Print the declared runtime package request for phoxal-host inspect.
    Requirements {
        /// Saved System XML or a Project with its own System.
        source: PathBuf,
    },
    /// Verify runtime APT requirements against a saved Host report.
    ///
    /// Compares one saved System's requirements with package evidence from the supplied file.
    Verify {
        /// Saved System XML or a Project with its own System.
        source: PathBuf,
        /// Saved JSON report from phoxal-host inspect.
        #[arg(long, value_name = "FILE")]
        report: PathBuf,
    },
    /// List the authored interfaces from which each physical Driver can reach its Host.
    Bindings {
        /// Saved System, Project, Scene, or Component XML.
        source: PathBuf,
    },
    /// Export the authored GPIO requirements for one Development Host review.
    GpioRequirements {
        /// Saved System XML or a Project with its own System.
        source: PathBuf,
    },
    /// Export the authored RS485 buses for one Development Host serial binding review.
    SerialRequirements {
        /// Saved System XML or a Project with its own System.
        source: PathBuf,
    },
    /// Export the authored raw USB requirements for a Development Host.
    UsbRequirements {
        /// Saved System XML or a Project with its own System.
        source: PathBuf,
    },
}

#[cfg(unix)]
#[derive(clap::Args)]
struct HardwareEndpoint {
    /// Development Host IP address and service port.
    address: std::net::SocketAddr,
    /// The workstation's private enrollment directory for this Host.
    #[arg(long, value_name = "DIRECTORY")]
    enrollment: PathBuf,
}

#[cfg(unix)]
#[derive(Subcommand)]
enum HostHardwareCommand {
    /// Show the Host's current hardware test state.
    Status {
        #[command(flatten)]
        endpoint: HardwareEndpoint,
    },
    /// Print the portable report for a completed hardware test owned by this workstation.
    Report {
        /// Exact test ID returned by Prepare or Status.
        test: String,
        #[command(flatten)]
        endpoint: HardwareEndpoint,
    },
    /// List a prepared hardware test's public Controller ports and payload types.
    Ports {
        /// Exact test ID returned by Prepare or Status.
        test: String,
        #[command(flatten)]
        endpoint: HardwareEndpoint,
    },
    /// Read the latest State or recent Events from a public Controller output.
    Observe {
        /// Exact test ID returned by Prepare or Status.
        test: String,
        /// Public State or Event name from the Controller catalog.
        port: String,
        #[command(flatten)]
        endpoint: HardwareEndpoint,
    },
    /// Initialize a staged candidate with device I/O disabled.
    Prepare {
        /// Exact candidate ID returned by `host stage`.
        candidate: String,
        #[command(flatten)]
        endpoint: HardwareEndpoint,
    },
    /// Authorize a ready hardware test to run autonomously for a fixed duration.
    Activate {
        /// Exact test ID returned by Prepare or Status.
        test: String,
        /// Authorized duration in milliseconds. Disconnecting does not end this test.
        #[arg(long, value_name = "MILLISECONDS")]
        autonomous_for_ms: u64,
        #[command(flatten)]
        endpoint: HardwareEndpoint,
    },
    /// Run a ready hardware test while this process maintains supervision.
    Supervise {
        /// Exact test ID returned by Prepare or Status.
        test: String,
        /// Maximum duration in milliseconds. Loss of supervision expires authority.
        #[arg(long, value_name = "MILLISECONDS")]
        for_ms: u64,
        /// Read JSON commands, one per line, from stdin and emit JSON receipts on stdout.
        #[arg(long)]
        stdin_commands: bool,
        #[command(flatten)]
        endpoint: HardwareEndpoint,
    },
    /// Stop the selected hardware test and release its resources.
    Stop {
        /// Exact test ID returned by Prepare or Status.
        test: String,
        #[command(flatten)]
        endpoint: HardwareEndpoint,
    },
}

#[cfg(unix)]
impl HostHardwareCommand {
    fn execute(self) -> Result<bool, String> {
        use phoxal_host::management::{hardware, runtime};

        let runtime = runtime()?;
        runtime.block_on(async move {
            let status = match self {
                Self::Status { endpoint } => {
                    hardware::status(&endpoint.enrollment, endpoint.address).await
                }
                Self::Report { test, endpoint } => {
                    let status = hardware::status(&endpoint.enrollment, endpoint.address).await?;
                    return host_service_result(&hardware::TestReport::capture(&status, &test)?);
                }
                Self::Ports { test, endpoint } => {
                    let catalog =
                        hardware::ports(&endpoint.enrollment, endpoint.address, &test).await?;
                    return host_service_result(&catalog);
                }
                Self::Observe {
                    test,
                    port,
                    endpoint,
                } => {
                    let observation =
                        hardware::observe(&endpoint.enrollment, endpoint.address, &test, &port)
                            .await?;
                    return host_service_result(&observation);
                }
                Self::Prepare {
                    candidate,
                    endpoint,
                } => hardware::prepare(&endpoint.enrollment, endpoint.address, &candidate).await,
                Self::Activate {
                    test,
                    autonomous_for_ms,
                    endpoint,
                } => {
                    hardware::activate(
                        &endpoint.enrollment,
                        endpoint.address,
                        &test,
                        autonomous_for_ms,
                    )
                    .await
                }
                Self::Supervise {
                    test,
                    for_ms,
                    stdin_commands,
                    endpoint,
                } => {
                    if stdin_commands {
                        return hardware_commands::supervise(&endpoint, &test, for_ms).await;
                    }
                    hardware::supervise_for(
                        &endpoint.enrollment,
                        endpoint.address,
                        &test,
                        for_ms,
                        || false,
                    )
                    .await
                }
                Self::Stop { test, endpoint } => {
                    hardware::stop(&endpoint.enrollment, endpoint.address, &test).await
                }
            }?;
            host_service_result(&status)
        })
    }
}

#[derive(Subcommand)]
enum ReleaseCommand {
    /// List linked source directories eligible for reference-only packaging.
    Sources {
        /// Saved Project directory or project.xml.
        project: PathBuf,
    },
    /// Verify the recorded files, artifacts and restored sources of an extracted release.
    Verify {
        /// Path to release.json beside the extracted Project and artifacts.
        manifest: PathBuf,
    },
    /// Package exact simulation Builds, passing Scenario artifacts and hardware candidates.
    #[command(group(clap::ArgGroup::new("artifacts").required(true).multiple(true).args(["build", "tested", "hardware"])))]
    Create {
        /// Saved Project directory or project.xml.
        project: PathBuf,
        /// Name written to the release manifest.
        #[arg(long)]
        name: String,
        /// New ZIP file to write.
        #[arg(long, value_name = "ZIP")]
        output: PathBuf,
        /// Directory from build --release-ready, repeat for distinct targets.
        #[arg(long, value_name = "DIR")]
        build: Vec<PathBuf>,
        /// Directory from test --artifacts --release-ready. Repeat to include multiple passing runs.
        #[arg(long, value_name = "DIR")]
        tested: Vec<PathBuf>,
        /// Directory from build --physical --release-ready, optionally with hardware-test.json.
        #[arg(long, value_name = "DIR")]
        hardware: Vec<PathBuf>,
        /// Record the linked source without bundling its files. Use a path from release sources.
        #[arg(long, value_name = "ARCHIVE_DIR")]
        reference_only: Vec<PathBuf>,
    },
}

fn execute(command: Command) -> Result<bool, String> {
    match command {
        Command::Library { command } => {
            command.execute()?;
            Ok(true)
        }
        Command::Project { command } => {
            command.execute()?;
            Ok(true)
        }
        Command::Release {
            command: ReleaseCommand::Sources { project },
        } => {
            let project = phoxal_tooling::project::Project::open(project)?;
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let sources = crate::release::reference::list(&project, &cancel)?;
            writeln!(
                std::io::stdout(),
                "{}",
                serde_json::json!({ "sources": sources })
            )
            .map_err(|error| error.to_string())?;
            Ok(true)
        }
        Command::Release {
            command: ReleaseCommand::Verify { manifest },
        } => {
            let cancel = terminal_cancellation()?;
            let progress = progress::Progress::start("Verifying extracted release files…")?;
            let report = crate::release::verify::extracted(&manifest, &cancel)?;
            drop(progress);
            serde_json::to_writer(std::io::stdout(), &report).map_err(|error| error.to_string())?;
            writeln!(std::io::stdout()).map_err(|error| error.to_string())?;
            Ok(true)
        }
        Command::Release {
            command:
                ReleaseCommand::Create {
                    project,
                    name,
                    output,
                    build,
                    tested,
                    hardware,
                    reference_only,
                },
        } => {
            use std::sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            };
            let project = phoxal_tooling::project::Project::open(project)?;
            let cancel = Arc::new(AtomicBool::new(false));
            let signal = Arc::clone(&cancel);
            ctrlc::set_handler(move || signal.store(true, Ordering::Release))
                .map_err(|error| error.to_string())?;
            let artifacts = crate::release::export_selected(
                &project,
                &name,
                crate::release::SelectedArtifacts {
                    builds: &build,
                    tested: &tested,
                    hardware: &hardware,
                },
                &reference_only,
                &output,
                &cancel,
            )?;
            writeln!(
                std::io::stdout(),
                "{}",
                serde_json::json!({
                    "status": "created", "output": output, "artifacts": artifacts,
                })
            )
            .map_err(|error| error.to_string())?;
            Ok(true)
        }
        Command::Component { command } => {
            command.execute()?;
            Ok(true)
        }
        Command::System { command } => {
            command.execute()?;
            Ok(true)
        }
        Command::Host {
            command: HostCommand::Requirements { source },
        } => host_requirements(&source),
        Command::Host {
            command: HostCommand::Verify { source, report },
        } => host_verify(&source, &report),
        Command::Host {
            command: HostCommand::Bindings { source },
        } => host_bindings(&source),
        Command::Host {
            command: HostCommand::GpioRequirements { source },
        } => host_gpio_requirements(&source),
        Command::Host {
            command: HostCommand::SerialRequirements { source },
        } => host_serial_requirements(&source),
        Command::Host {
            command: HostCommand::UsbRequirements { source },
        } => host_usb_requirements(&source),
        #[cfg(unix)]
        Command::Host {
            command: HostCommand::Hardware { command },
        } => command.execute(),
        #[cfg(unix)]
        Command::Host {
            command: HostCommand::Discover,
        } => host_service_result(&phoxal_host::management::discovery::browse(
            &std::sync::atomic::AtomicBool::new(false),
        )?),
        #[cfg(unix)]
        Command::Host {
            command:
                HostCommand::Status {
                    address,
                    enrollment,
                },
        } => {
            let runtime = phoxal_host::management::runtime()?;
            let status =
                runtime.block_on(phoxal_host::management::inspect(&enrollment, address))?;
            host_service_result(&status)
        }
        #[cfg(unix)]
        Command::Host {
            command:
                HostCommand::Stage {
                    candidate,
                    address,
                    enrollment,
                },
        } => {
            let runtime = phoxal_host::management::runtime()?;
            let staged = runtime.block_on(phoxal_host::management::stage(
                &enrollment,
                address,
                &candidate,
            ))?;
            host_service_result(&staged)
        }
        #[cfg(unix)]
        Command::Host {
            command:
                HostCommand::CheckPackages {
                    candidate,
                    address,
                    enrollment,
                },
        } => {
            let runtime = phoxal_host::management::runtime()?;
            let report = runtime.block_on(phoxal_host::management::check_packages(
                &enrollment,
                address,
                &candidate,
            ))?;
            host_service_result(&report)?;
            Ok(report.packages_match)
        }
        #[cfg(unix)]
        Command::Behavior { command } => {
            command.execute()?;
            Ok(true)
        }
        Command::Cad { command } => {
            use std::sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            };
            let cancelled = Arc::new(AtomicBool::new(false));
            let signal = cancelled.clone();
            ctrlc::set_handler(move || signal.store(true, Ordering::Release))
                .map_err(|error| error.to_string())?;
            let report = match command {
                #[cfg(unix)]
                CadCommand::Import(import) => serde_json::to_value(import.execute(&cancelled)?)
                    .map_err(|error| error.to_string())?,
                #[cfg(unix)]
                CadCommand::Inspect { source, solid } => {
                    crate::studio_session::inspect_cad(&source, solid)?;
                    return Ok(true);
                }
                CadCommand::Measure { source, input } => {
                    use crate::assets::measurement;
                    let bytes = crate::file_io::read(&input, 40 * 1024)
                        .map_err(|error| format!("{}: {error}", input.display()))?;
                    let mut request =
                        serde_json::from_slice::<measurement::DistanceRequest>(&bytes)
                            .map_err(|error| format!("{}: {error}", input.display()))?;
                    request.resolve_reference_paths(&input)?;
                    cad_measurement(
                        &source,
                        measurement::Request::Distance(Box::new(request)),
                        &cancelled,
                    )?
                }
                CadCommand::Plane { source, input } => {
                    use crate::assets::measurement;
                    let bytes = crate::file_io::read(&input, 40 * 1024)
                        .map_err(|error| format!("{}: {error}", input.display()))?;
                    let mut request = serde_json::from_slice::<measurement::PlaneRequest>(&bytes)
                        .map_err(|error| format!("{}: {error}", input.display()))?;
                    request.resolve_reference_path(&input)?;
                    let _progress = progress::Progress::start("Capturing the exact face…")?;
                    cad_measurement(&source, measurement::Request::Plane(request), &cancelled)?
                }
                CadCommand::Clearance { source, between } => {
                    use crate::assets::{clearance, measurement};
                    let solids = between.try_into().map_err(|_| "Choose two Solids.")?;
                    cad_measurement(
                        &source,
                        measurement::Request::Clearance(clearance::Request { solids }),
                        &cancelled,
                    )?
                }
                CadCommand::AttachmentFit { source, attachment } => {
                    let report = crate::assets::attachment_fit::inspect_saved(
                        &source,
                        attachment.as_deref(),
                        &cancelled,
                    )?;
                    serde_json::to_value(report).map_err(|error| error.to_string())?
                }
                CadCommand::Export {
                    source,
                    output,
                    solid,
                } => {
                    let exported =
                        crate::assets::export(&source, solid.as_deref(), &output, &cancelled)?;
                    serde_json::json!({
                        "output": output,
                        "solids": exported.solids,
                        "frame": exported.frame,
                    })
                }
                CadCommand::Pick {
                    source,
                    solid,
                    kind,
                    origin,
                    direction,
                    range,
                    tolerance,
                } => {
                    let ray = crate::assets::step::PickRay {
                        kind,
                        origin: origin
                            .try_into()
                            .map_err(|_| "Use three origin coordinates")?,
                        direction: direction
                            .try_into()
                            .map_err(|_| "Use three direction coordinates")?,
                        range,
                        tolerance,
                    };
                    use crate::assets::step::PickKind;
                    match kind {
                        PickKind::StockFace => {
                            let report =
                                crate::assets::pick_stock_face(&source, &solid, ray, &cancelled)?;
                            serde_json::json!({"solid": solid, "frame": "solid", "hit": report.hit, "reason": report.reason})
                        }
                        PickKind::BaseEdge | PickKind::BaseFace => serde_json::to_value(
                            crate::assets::pick_cad_base(&source, &solid, ray, &cancelled)?,
                        )
                        .map_err(|error| error.to_string())?,
                        _ => {
                            let hit = crate::assets::pick(&source, &solid, ray, &cancelled)?;
                            serde_json::json!({"solid": solid, "frame": "solid", "hit": hit})
                        }
                    }
                }
                CadCommand::ResolveStockFace {
                    source,
                    solid,
                    base,
                    side,
                    anchor,
                } => {
                    let base = phoxal::model::identity::ObjectId::new(base)
                        .map_err(|error| error.to_string())?;
                    let axis = crate::model::Axis::parse(&side)
                        .ok_or("Choose a signed Box axis from +X, -X, +Y, -Y, +Z or -Z")?;
                    let tangent_m: [f64; 2] = anchor
                        .try_into()
                        .map_err(|_| "Use two tangential anchor coordinates")?;
                    let anchor = crate::assets::step::StockAnchor {
                        side: axis,
                        tangent_m,
                    };
                    let outcome = crate::assets::resolve_stock_face(
                        &source, &solid, &base, anchor, &cancelled,
                    )?;
                    let (point, reason) = match outcome {
                        Ok(point) => (Some(point), None),
                        Err(reason) => (None, Some(reason)),
                    };
                    serde_json::json!({
                        "solid": solid, "frame": "solid", "base_feature": base.as_str(),
                        "side": side, "anchor_m": tangent_m, "point_m": point, "reason": reason,
                    })
                }
                CadCommand::Replace {
                    source,
                    solid,
                    step,
                    accept,
                } => {
                    let replacement = crate::assets::replacement::replace_saved(
                        &source,
                        &solid,
                        &step,
                        accept.as_deref(),
                        &cancelled,
                    )?;
                    serde_json::to_value(replacement).map_err(|error| error.to_string())?
                }
            };
            let mut stdout = std::io::stdout().lock();
            serde_json::to_writer(&mut stdout, &report).map_err(|error| error.to_string())?;
            writeln!(stdout).map_err(|error| error.to_string())?;
            Ok(true)
        }
        #[cfg(unix)]
        Command::Studio { command } => {
            match command {
                StudioCommand::List => crate::studio_session::list()?,
                StudioCommand::Inspect { target } => crate::studio_session::inspect(
                    target.project.as_deref(),
                    target.session.as_deref(),
                )?,
                StudioCommand::Edit {
                    if_revision,
                    input,
                    dry_run,
                    target,
                } => crate::studio_session::edit(
                    &input,
                    if_revision,
                    target.project.as_deref(),
                    target.session.as_deref(),
                    dry_run,
                )?,
                StudioCommand::Run { command } => command.execute()?,
            }
            Ok(true)
        }
        Command::Viewport {
            command:
                ViewportCommand::Render {
                    source,
                    output,
                    view,
                    focus,
                    isolate,
                    overlay,
                    section,
                    section_face,
                    section_origin,
                    section_direction,
                    section_offset_mm,
                    section_flip,
                },
        } => {
            use crate::viewport::section::{SavedFace, SavedPlane, SavedSection};
            use std::sync::{
                Arc,
                atomic::{AtomicBool, Ordering},
            };
            let cancelled = Arc::new(AtomicBool::new(false));
            let signal = cancelled.clone();
            ctrlc::set_handler(move || signal.store(true, Ordering::Release))
                .map_err(|error| error.to_string())?;
            let view = crate::viewport::independent::View {
                preset: view,
                target: focus,
                isolate,
                overlay,
            };
            let plane = if let Some(solid) = section_face {
                Some(SavedPlane::Face(SavedFace::new(
                    solid,
                    section_origin
                        .try_into()
                        .map_err(|_| "Use three section ray origin coordinates")?,
                    section_direction
                        .try_into()
                        .map_err(|_| "Use three section ray direction coordinates")?,
                )))
            } else {
                section
                    .map(|name| {
                        crate::source::CadPlane::parse(&name)
                            .map(SavedPlane::Principal)
                            .ok_or("Choose xy, xz, or yz for the section plane.")
                    })
                    .transpose()?
            };
            let section = plane.map(|plane| SavedSection {
                plane,
                offset_mm: section_offset_mm,
                flipped: section_flip,
            });
            let view = crate::viewport::headless::View {
                camera: view,
                section,
            };
            let report = crate::viewport::headless::render(&source, &output, view, &cancelled)?;
            let mut stdout = std::io::stdout().lock();
            serde_json::to_writer(&mut stdout, &report).map_err(|error| error.to_string())?;
            writeln!(stdout).map_err(|error| error.to_string())?;
            Ok(true)
        }
        Command::Viewport {
            command:
                ViewportCommand::Thumbnail {
                    source,
                    output,
                    light,
                    progress,
                },
        } => {
            use crate::viewport::headless;
            headless::render_thumbnail(&source, &output, light, || {
                if progress {
                    let _ = writeln!(
                        std::io::stdout().lock(),
                        "{}",
                        headless::THUMBNAIL_RENDERING
                    );
                }
            })?;
            Ok(true)
        }
        #[cfg(unix)]
        Command::Viewport {
            command:
                ViewportCommand::Capture {
                    output,
                    view,
                    focus,
                    isolate,
                    overlay,
                    target,
                },
        } => {
            let view = (view.is_some() || focus.is_some() || overlay.is_some()).then(|| {
                crate::viewport::independent::View {
                    preset: view.unwrap_or_default(),
                    target: focus,
                    isolate,
                    overlay,
                }
            });
            crate::studio_session::capture_viewport(
                &output,
                target.project.as_deref(),
                target.session.as_deref(),
                view,
            )?;
            Ok(true)
        }
        Command::BundleLinuxVmTools {
            contents,
            signing_identity,
        } => crate::linux_setup::bundle_tools(&contents, signing_identity.as_deref()),
        Command::SdkSource => {
            let source = crate::bindings::locked_sdk_directory()?;
            writeln!(std::io::stdout().lock(), "{}", source.display())
                .map_err(|error| error.to_string())?;
            Ok(true)
        }
        Command::SetupLinuxVm {
            ubuntu_image,
            raspberry_pi,
            raspberry_pi_assets,
            raspberry_pi_runtime,
        } => {
            if raspberry_pi || raspberry_pi_assets.is_some() || raspberry_pi_runtime {
                setup_pi_builder(
                    ubuntu_image.as_deref(),
                    raspberry_pi_assets.as_deref(),
                    raspberry_pi_runtime,
                )
            } else {
                crate::linux_setup::install(ubuntu_image.as_deref())
            }
        }
        Command::Check {
            source,
            driver_mode,
            target,
            physical,
        } => {
            if physical {
                check_physical(&source)
            } else {
                check(&source, driver_mode, target.as_deref())
            }
        }
        Command::Build {
            source,
            output,
            step_ns,
            release_ready,
            physical,
        } => {
            if physical {
                build::execute_physical(&source, &output, release_ready)?;
            } else {
                build::execute(&source, &output, step_ns, release_ready)?;
            }
            Ok(true)
        }
        Command::Validate {
            root,
            recover,
            physical,
        } => {
            if recover {
                #[cfg(unix)]
                let _lease = recover_write_owner(&root)?;
                crate::documents::recover_source(&root)?;
            }
            let resolved = validate_source(&root)?;
            let mut stdout = std::io::stdout().lock();
            if physical {
                for (scope, assignment) in crate::resources::physical::resolve(&resolved)? {
                    let driver = driver_scope(&scope);
                    writeln!(
                        stdout,
                        "{driver} Driver -> {} ({}, {}, {}, {})",
                        assignment.host,
                        assignment.target.os,
                        assignment.target.arch,
                        assignment.target.environment,
                        assignment.target.rust_target
                    )
                    .map_err(|error| error.to_string())?;
                }
            }
            writeln!(
                stdout,
                "{}: {} definitions, {} occurrences; source validation only",
                resolved.root().kind().name(),
                resolved.definitions.len(),
                resolved.occurrences.len()
            )
            .map_err(|error| error.to_string())?;
            Ok(true)
        }
        Command::Run {
            world,
            steps,
            diagnostics,
            camera,
            camera_output,
        } => stepped(
            &world,
            steps,
            diagnostics,
            camera.as_deref().zip(camera_output.as_deref()),
        ),
        Command::Test {
            scenario,
            all,
            seed,
            gravity_scale,
            ground_friction,
            report,
            artifacts,
            release_ready,
        } => {
            let cancelled = terminal_cancellation()?;
            let destination = artifacts
                .as_deref()
                .map(|path| test_artifacts::destination(path, &report))
                .transpose()?;
            let progress = progress::Progress::start("Checking Scenario inputs…")?;
            let paths = if all {
                progress.set("Finding authored Scenarios…");
                crate::scenario::discover_tests(&scenario)?
            } else {
                vec![scenario]
            };
            if gravity_scale
                .len()
                .max(1)
                .saturating_mul(ground_friction.len().max(1))
                > 256
            {
                return Err("Choose at most 256 parameter combinations".into());
            }
            let values = |series: Vec<f64>| {
                if series.is_empty() {
                    vec![None]
                } else {
                    series.into_iter().map(Some).collect()
                }
            };
            let friction = values(ground_friction);
            let parameters = values(gravity_scale)
                .into_iter()
                .flat_map(|gravity_scale| {
                    friction
                        .iter()
                        .map(move |ground_friction| crate::scenario::CaseParameters {
                            gravity_scale,
                            ground_friction: *ground_friction,
                        })
                })
                .collect::<Vec<_>>();
            let (results, capture) = if destination.is_some() {
                let [path] = paths.as_slice() else {
                    return Err("Choose one Scenario to export its tested application.".into());
                };
                crate::scenario::run_matrix_captured(
                    path,
                    &seed,
                    &parameters,
                    &cancelled,
                    |stage| progress.set(stage.label()),
                )
            } else {
                (
                    crate::scenario::run_matrix(&paths, &seed, &parameters, &cancelled, |stage| {
                        progress.set(stage.label())
                    }),
                    None,
                )
            };
            progress.set("Writing Scenario report…");
            let report_bytes = crate::scenario::report_bytes(&results)?;
            crate::scenario::export_bytes(&report_bytes, &report)?;
            drop(progress);
            writeln!(std::io::stdout(), "Scenario report: {}", report.display())
                .map_err(|error| error.to_string())?;
            for result in &results.results {
                for warning in &result.setup_warnings {
                    let _ = writeln!(
                        std::io::stderr(),
                        "Setup warning for {} (seed {}) · {warning}",
                        result.scenario,
                        result.seed
                    );
                }
            }
            if let Some(destination) = destination
                && results.passed()
            {
                let progress = progress::Progress::start("Exporting tested applications…")?;
                test_artifacts::export(
                    &destination,
                    &capture.ok_or("The passing Scenario did not retain an executable capture.")?,
                    &results,
                    &report_bytes,
                    release_ready,
                    &cancelled,
                )?;
                drop(progress);
                writeln!(
                    std::io::stdout(),
                    "Scenario artifacts saved to {}",
                    destination.path().display()
                )
                .map_err(|error| error.to_string())?;
            }
            Ok(results.passed())
        }
    }
}

fn cad_measurement(
    source: &std::path::Path,
    request: crate::assets::measurement::Request,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<serde_json::Value, String> {
    #[cfg(unix)]
    let report = crate::studio_session::measure_cad(source, request, cancel)?;
    #[cfg(not(unix))]
    let report = request.evaluate(&crate::resolution::resolve(source)?, cancel)?;
    serde_json::to_value(report).map_err(|error| error.to_string())
}

fn setup_pi_builder(
    ubuntu: Option<&std::path::Path>,
    assets: Option<&std::path::Path>,
    include_runtime: bool,
) -> Result<bool, String> {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&cancel);
    ctrlc::set_handler(move || signal.store(true, Ordering::Release))
        .map_err(|error| error.to_string())?;
    let progress = |stage: crate::linux_setup::Stage| {
        let _ = writeln!(std::io::stderr(), "{}", stage.label());
    };
    let (installation, reused) =
        crate::linux_setup::pi_builder::ensure(ubuntu, assets, &cancel, progress)?;
    let mut receipt = serde_json::json!({
        "status": "ready",
        "target": "armv7-unknown-linux-gnueabihf",
        "compile_only": !include_runtime,
        "reused": reused,
        "installation": installation,
    });
    if include_runtime {
        let (runtime, reused) = crate::linux_setup::pi_runtime::ensure(ubuntu, &cancel, progress)?;
        receipt["runtime"] = serde_json::json!({ "installation": runtime, "reused": reused });
    }
    writeln!(std::io::stdout(), "{receipt}").map_err(|error| error.to_string())?;
    Ok(true)
}

#[cfg(unix)]
fn recover_write_owner(
    path: &std::path::Path,
) -> Result<phoxal_project::ownership::WriteLease, String> {
    let directory = if path.is_dir() {
        path
    } else {
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."))
    };
    let directory = directory
        .canonicalize()
        .map_err(|error| error.to_string())?;
    let project = phoxal_tooling::project::reference_directory(&directory)
        .or_else(|| phoxal_tooling::project::directory(&directory));
    crate::studio_session::acquire_saved_write(project.unwrap_or(&directory))
}

fn validate_source(path: &std::path::Path) -> Result<crate::resolution::ResolvedRoot, String> {
    let root = crate::resolution::resolve(path)?;
    root.require_valid()?;
    crate::powered::build::settings::validate_source(&root)?;
    Ok(root)
}

fn driver_scope(scope: &crate::resources::Scope) -> String {
    if scope.is_empty() {
        "Component".into()
    } else {
        scope
            .iter()
            .map(|id| id.as_str())
            .collect::<Vec<_>>()
            .join("/")
    }
}

#[cfg(unix)]
fn host_service_result(value: &impl serde::Serialize) -> Result<bool, String> {
    let mut output = std::io::stdout().lock();
    serde_json::to_writer_pretty(&mut output, value).map_err(|error| error.to_string())?;
    writeln!(output).map_err(|error| error.to_string())?;
    Ok(true)
}

fn host_request(source: &std::path::Path) -> Result<phoxal_host::Request, String> {
    let entry = build::system_entry(source)?;
    let root = validate_source(&entry)?;
    if root.root().kind() != crate::source::Kind::System {
        return Err("Choose a saved System for the Development Host request.".into());
    }
    let assignments = crate::resources::physical::resolve(&root)?;
    let cancel = terminal_cancellation()?;
    let reports = crate::powered::build::hardware::requirements(
        &root,
        &assignments,
        &cancel,
        &report_build_environment,
    )?;
    let [system] = reports.as_slice() else {
        return Err("Choose one executable Linux System with a supported Computing Host.".into());
    };
    system.host_request()
}

fn host_requirements(source: &std::path::Path) -> Result<bool, String> {
    let request = host_request(source)?;
    let mut output = std::io::stdout().lock();
    serde_json::to_writer(&mut output, &request).map_err(|error| error.to_string())?;
    writeln!(output).map_err(|error| error.to_string())?;
    Ok(true)
}

fn host_verify(source: &std::path::Path, path: &std::path::Path) -> Result<bool, String> {
    use phoxal_host::{REPORT_LIMIT, Report};

    let bytes = crate::file_io::read(path, REPORT_LIMIT)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let request = host_request(source)?;
    let report = Report::from_json(&request, &bytes)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let mut output = std::io::stdout().lock();
    output
        .write_all(&report.to_json()?)
        .and_then(|_| writeln!(output))
        .map_err(|error| error.to_string())?;
    Ok(report.compatible_packages())
}

fn host_bindings(source: &std::path::Path) -> Result<bool, String> {
    let root = crate::resolution::resolve(build::system_entry(source)?)?;
    let placements = crate::resources::physical::resolve(&root)?;
    let mut host_interface_groups = std::collections::BTreeMap::new();
    let mut drivers = Vec::with_capacity(placements.len());
    for (component, placement) in &placements {
        let mut resources = Vec::with_capacity(placement.bindings.len());
        for binding in &placement.bindings {
            let first = binding
                .candidates
                .first()
                .ok_or("A physical binding has no reachable Host interface.")?;
            // A scoped interface belongs to one connected group. List a shared bus once.
            let group = first.origin.to_string();
            host_interface_groups
                .entry(group.clone())
                .or_insert_with(|| {
                    binding
                        .candidates
                        .iter()
                        .map(|interface| {
                            serde_json::json!({
                                "interface": interface.origin.to_string(),
                                "kind": interface.kind.name(),
                            })
                        })
                        .collect::<Vec<_>>()
                });
            resources.push(serde_json::json!({
                "requirement": binding.requirement.as_str(),
                "kind": binding.kind.name(),
                "component_interface": binding.local_interface.to_string(),
                "host_interface_group": group,
            }));
        }
        let target = &placement.target;
        drivers.push(serde_json::json!({
            "component": component.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
            "host": placement.host.to_string(),
            "target": {
                "os": target.os.as_str(),
                "arch": target.arch.as_str(),
                "environment": target.environment.as_str(),
                "rust_target": target.rust_target.as_str(),
            },
            "resources": resources,
        }));
    }
    let output = serde_json::json!({
        "schema": 1,
        "drivers": drivers,
        "host_interface_groups": host_interface_groups,
    });
    writeln!(std::io::stdout().lock(), "{output}").map_err(|error| error.to_string())?;
    Ok(true)
}

fn host_gpio_requirements(source: &std::path::Path) -> Result<bool, String> {
    let root = validate_source(&build::system_entry(source)?)?;
    let bytes = crate::powered::build::hardware::gpio_requirements(&root)?.to_json()?;
    std::io::stdout()
        .lock()
        .write_all(&bytes)
        .map_err(|error| error.to_string())?;
    Ok(true)
}

fn host_serial_requirements(source: &std::path::Path) -> Result<bool, String> {
    let root = validate_source(&build::system_entry(source)?)?;
    let bytes = crate::powered::build::hardware::serial_requirements(&root)?.to_json()?;
    let mut output = std::io::stdout().lock();
    output
        .write_all(&bytes)
        .and_then(|_| writeln!(output))
        .map_err(|error| error.to_string())?;
    Ok(true)
}

fn host_usb_requirements(source: &std::path::Path) -> Result<bool, String> {
    let root = validate_source(&build::system_entry(source)?)?;
    let bytes = crate::powered::build::hardware::usb_requirements(&root)?.to_json()?;
    let mut output = std::io::stdout().lock();
    output
        .write_all(&bytes)
        .and_then(|_| writeln!(output))
        .map_err(|error| error.to_string())?;
    Ok(true)
}

fn check_physical(source: &std::path::Path) -> Result<bool, String> {
    let root = crate::resolution::resolve(build::system_entry(source)?)?;
    let assignments = crate::resources::physical::resolve(&root)?;
    let cancel = terminal_cancellation()?;
    let systems = crate::powered::build::hardware::check(
        &root,
        &assignments,
        &cancel,
        &report_check_progress,
    )?;
    if assignments.is_empty() && systems.is_empty() {
        return Err(
            "This source has no executable physical System or physically assigned Component Driver."
                .into(),
        );
    }
    let package_list = |packages: &[crate::runtime::native::linux_vm::apt::Requirement]| {
        if packages.is_empty() {
            "none".into()
        } else {
            packages
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    let mut checked = std::collections::BTreeSet::new();
    let mut standalone_checked = std::collections::BTreeSet::new();
    let mut stderr = std::io::stderr().lock();
    let mut success = true;
    for report in systems {
        let system = if report.system.is_empty() {
            "System".into()
        } else {
            format!("System {}", driver_scope(&report.system))
        };
        if report.target.os.as_str() == "linux" {
            let packages = package_list(&report.runtime_apt);
            writeln!(
                stderr,
                "Declared runtime APT requirements for {system} on {} ({}, {}): {packages}",
                report.host, report.target.rust_target, report.target.environment,
            )
            .map_err(|error| error.to_string())?;
        }
        writeln!(
            stderr,
            "{system} hardware compile check -> {} ({})\n{}",
            report.host,
            report.target.rust_target,
            report.constructor.label(report.success),
        )
        .map_err(|error| error.to_string())?;
        if let Some(reason) = report.constructor.skip_reason() {
            writeln!(stderr, "{reason}").map_err(|error| error.to_string())?;
        }
        writeln!(stderr, "{}", report.diagnostics).map_err(|error| error.to_string())?;
        success &= report.success;
    }
    for (scope, assignment) in &assignments {
        let driver = driver_scope(scope);
        let target = &assignment.target;
        writeln!(
            stderr,
            "{driver} Driver -> {} ({})",
            assignment.host, target.rust_target
        )
        .map_err(|error| error.to_string())?;
        let key = (
            &assignment.manifest,
            &target.rust_target,
            &target.os,
            &target.arch,
            &target.environment,
        );
        checked.insert(key);
        if root.system_owner(scope).is_some() || !standalone_checked.insert(key) {
            continue;
        }
        match workspace::check(
            &assignment.manifest,
            workspace::Mode::Hardware,
            Some(workspace::Target::Physical(target)),
            &cancel,
            report_build_environment,
        ) {
            Ok(check) => {
                if let Some(runtime_apt) = check.runtime_apt {
                    match runtime_apt {
                        Ok(requirements) => {
                            let requirements = package_list(&requirements);
                            writeln!(stderr, "Declared runtime APT requirements for this hardware workspace: {requirements}")
                                .map_err(|error| error.to_string())?;
                        }
                        Err(error) => {
                            success = false;
                            writeln!(
                                stderr,
                                "Invalid APT declarations for this hardware workspace: {error}"
                            )
                            .map_err(|error| error.to_string())?;
                        }
                    }
                }
                success &= check.output.success;
                writeln!(stderr, "{}", check.output.diagnostics())
                    .map_err(|error| error.to_string())?;
            }
            Err(error) => {
                success = false;
                writeln!(stderr, "{}: {error}", assignment.manifest.display())
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    if success && !assignments.is_empty() {
        writeln!(
            stderr,
            "Checked {} hardware packages for {} Driver occurrences.",
            checked.len(),
            assignments.len()
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(success)
}

fn check(
    source: &std::path::Path,
    driver_mode: Option<workspace::Mode>,
    target: Option<&str>,
) -> Result<bool, String> {
    use crate::powered::build;
    let cancel = terminal_cancellation()?;
    let output = if source.file_name().is_some_and(|name| name == "Cargo.toml") {
        workspace::check(
            source,
            driver_mode.unwrap_or(workspace::Mode::Api),
            target.map(workspace::Target::Rust),
            &cancel,
            report_build_environment,
        )?
        .output
    } else {
        if driver_mode.is_some() || target.is_some() {
            return Err(
                "--driver-mode and --target require the authored driver/Cargo.toml workspace"
                    .into(),
            );
        }
        let root = crate::resolution::resolve(source)?;
        if root.root().kind() == crate::source::Kind::Component
            && let Some(driver) = root
                .root()
                .definition()
                .integration()
                .and_then(|integration| integration.driver.as_ref())
        {
            let manifest = root
                .entry
                .parent()
                .ok_or("The Component has no source folder.")?
                .join(&driver.manifest);
            let (output, inputs) =
                build::check_driver_source(&root.entry, &manifest, &cancel, report_check_progress)?;
            if inputs.changed() {
                return Err("The Driver source changed during the check. Check again.".into());
            }
            writeln!(std::io::stderr(), "{}", output.diagnostics())
                .map_err(|error| error.to_string())?;
            return Ok(output.success);
        }
        let has_scenario_program = matches!(
            root.root().definition(),
            crate::source::Definition::Scenario(scenario) if scenario.program.is_some()
        );
        match build::composition::check(&root, &cancel, &report_check_progress)? {
            Some(output) if !has_scenario_program || !output.success => output,
            composition => {
                if let Some(output) = composition {
                    writeln!(std::io::stderr(), "{}", output.diagnostics())
                        .map_err(|error| error.to_string())?;
                }
                let build::ProgramProject::Staged {
                    manifest,
                    lease: _lease,
                } = build::program_project(source, None, &cancel)?
                else {
                    return Err(
                        "Check a Driver through its Component or workspace manifest.".into(),
                    );
                };
                let directory = manifest.parent().ok_or("Missing prepared Cargo package")?;
                build::check_relocated_program(directory, &cancel, report_build_environment)?
            }
        }
    };
    writeln!(std::io::stderr(), "{}", output.diagnostics()).map_err(|error| error.to_string())?;
    Ok(output.success)
}

fn report_build_environment(stage: crate::linux_setup::Stage) {
    let _ = writeln!(std::io::stderr(), "{}", stage.label());
}

fn report_check_progress(stage: Option<crate::linux_setup::Stage>) {
    if let Some(stage) = stage {
        report_build_environment(stage);
    }
}

fn terminal_cancellation() -> Result<std::sync::Arc<std::sync::atomic::AtomicBool>, String> {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::Release))
        .map_err(|error| error.to_string())?;
    Ok(cancel)
}

fn stepped(
    path: &std::path::Path,
    steps: u64,
    diagnostics: bool,
    camera_capture: Option<(&str, &std::path::Path)>,
) -> Result<bool, String> {
    use serde_json::json;
    use std::sync::atomic::Ordering;

    if steps == 0 || steps > 1_000_000 {
        return Err("steps must be 1 to 1000000".into());
    }
    let camera_capture = camera_capture
        .map(|(address, path)| {
            let sensor = address
                .parse::<crate::assembly::Address>()
                .map_err(|error| format!("Camera address {address:?}: {error}"))?;
            crate::viewport::png::require_new(path)?;
            Ok::<_, String>((sensor, path))
        })
        .transpose()?;
    let cancel = terminal_cancellation()?;
    let progress = progress::Progress::start("Resolving the saved simulation source…")?;
    let root = crate::resolution::resolve(path)?;
    let kind = root.root().kind();
    let (root, preview, _preview_directory) = if kind.is_assembly() {
        progress.set("Preparing the preview on Default ground…");
        let preview = json!({
            "source": root.entry,
            "kind": kind.name(),
            "environment": "default_ground",
        });
        let staged = crate::try_system::stage_saved_preview(&root)?;
        (staged.root, Some(preview), Some(staged.directory))
    } else {
        (root, None, None)
    };
    let preview_kind = preview.as_ref().map(|_| kind);
    let prepared = crate::run::Prepared::capture_cli_run(root, &cancel, preview_kind, |stage| {
        progress.set(stage.label());
    })?;
    let mode = if prepared.powered.plan.drivers.is_empty() {
        "passive"
    } else {
        "powered"
    };
    let builds = (mode == "powered").then(|| {
        let mut builds = CargoBuilds::default();
        for host in prepared.powered.hosts.values() {
            builds.add(&host.builds);
        }
        builds
    });
    progress.set(crate::run::PreparationStage::Simulation.label());
    let mut simulation =
        crate::run::Simulation::new(prepared, phoxal::model::identity::RunGeneration::INITIAL)?;
    let mut recent_ports = diagnostics.then(crate::run_observation::ports::Recent::default);
    if diagnostics {
        simulation.observe_port_activity();
    }
    progress.set(format!("Running simulation for {steps} steps…"));
    for _ in 0..steps {
        if cancel.load(Ordering::Acquire) {
            return Err("Simulation cancelled.".into());
        }
        simulation.step()?;
        if let Some(ports) = &mut recent_ports {
            for entry in simulation.take_port_activity() {
                ports.push(entry);
            }
        }
    }
    progress.set("Collecting simulation results…");
    let observed = simulation.observation();
    let faulted = !observed.powered.host_faults.is_empty();
    let root = &simulation.prepared.root;
    let system_power = root
        .occurrences
        .iter()
        .filter(|occurrence| {
            root.definitions[&occurrence.source].document.kind() == crate::source::Kind::System
        })
        .map(|occurrence| {
            crate::run_observation::system_power_report(
                &simulation.prepared.powered.plan,
                &observed.powered,
                &occurrence.path.instances,
            )
        })
        .collect::<Vec<_>>();
    let batteries = observed
        .powered
        .batteries
        .keys()
        .filter_map(|origin| {
            crate::run_observation::battery_report(
                &simulation.prepared.powered.plan,
                &observed.powered,
                origin,
            )
        })
        .collect::<Vec<_>>();
    let mut report = json!({
        "body_layout": {
            "authored_solids": observed.bodies.len(),
            "solver_bodies": simulation.solver_body_count(),
        },
        "status": if faulted { "faulted" } else { "finished" },
        "mode": mode,
        "host_transport": (mode == "powered").then_some(HostMode::LinuxVm.transport()),
        "physics": "rapier3d-f64 0.36.1",
        "platform": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        "run": observed.identity.run.as_str(),
        "generation": observed.identity.generation.get(),
        "configuration": observed.identity.configuration.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
        "tick": observed.tick,
        "time_ns": observed.time_ns,
        "system_power": system_power,
        "batteries": batteries,
        "bodies": observed.poses.iter().map(|(id, pose)| {
            let body = &observed.bodies[id];
            json!({
                "occurrence": id.to_string(), "position_m": pose.position, "rotation_xyzw": pose.rotation,
                "contacts": body.contacts, "predictive_contacts": body.predictive_contacts,
            })
        }).collect::<Vec<_>>(),
        "joints": observed.coordinates.iter().map(|(id, value)| json!({
            "occurrence": id.to_string(), "coordinate": value, "velocity": observed.joint_velocities.get(id),
        })).collect::<Vec<_>>(),
        "actuation": observed.actuation.iter().map(|(id, step)| json!({
            "occurrence": id.to_string(),
            "target": step.target.map(|(mode, value)| json!({"mode": mode, "value": value})),
            "requested_effort": step.requested_effort, "applied_effort": step.applied_effort,
            "work_j": step.work_j, "electrical_j": step.electrical_j,
            "impulse_speeds": step.impulse_speeds,
            "limit": step.limit.map(|limit| format!("{limit:?}")),
        })).collect::<Vec<_>>(),
        "perception": observed.powered.perception.iter().map(|(id, sample)| {
            let reading = match &sample.value {
                Some(phoxal::driver::SampleValue::Camera(camera)) => {
                    let format = match camera.pixels {
                        phoxal::physical::CameraPixels::Depth(_) => "depth16",
                        phoxal::physical::CameraPixels::Rgb(_) => "rgb8",
                    };
                    json!({"Camera": {
                        "width": camera.width, "height": camera.height,
                        "intrinsics": camera.intrinsics, "format": format,
                    }})
                }
                value => json!(value),
            };
            json!({
                "occurrence": id.to_string(), "sampled_at_ns": sample.sampled_at_ns,
                "delivered_at_ns": sample.delivered_at_ns, "valid_until_ns": sample.valid_until_ns,
                "validity": sample.validity, "reading": reading,
            })
        }).collect::<Vec<_>>(),
        "lights": observed.powered.lights.iter().map(|(id, step)| json!({
            "occurrence": id.to_string(),
            "current_on": step.current_on,
            "request_active": step.request_active,
            "energy_j": step.energy_j,
        })).collect::<Vec<_>>(),
        "vacuums": observed.powered.vacuums.iter().map(|(id, step)| json!({
            "occurrence": id.to_string(),
            "state": step.state,
            "powered": step.powered,
            "requested": step.requested,
            "force_n": step.force_n,
            "energy_j": step.energy_j,
        })).collect::<Vec<_>>(),
        "host_faults": observed.powered.host_faults.iter().map(|(host, fault)| json!({
            "host": host.to_string(), "time_ns": fault.time_ns, "message": fault.message,
        })).collect::<Vec<_>>(),
    });
    if let Some(preview) = preview {
        report["preview"] = preview;
    }
    if let Some(builds) = builds {
        report["cargo_builds"] = json!(builds);
    }
    if !simulation.prepared.setup_warnings.is_empty() {
        report["setup_warnings"] = json!(simulation.prepared.setup_warnings);
    }
    if let Some(ports) = recent_ports {
        let (entries, expired) = ports.report();
        report["recent_port_activity"] = json!(entries);
        report["expired_port_entries"] = json!(expired);
        report["driver_logs"] = json!(
            observed
                .powered
                .logs
                .iter()
                .map(|log| json!({
                    "host": log.host.to_string(),
                    "time_ns": log.time_ns,
                    "level": log.level,
                    "message": log.message,
                }))
                .collect::<Vec<_>>()
        );
        report["dropped_driver_logs"] = json!(
            observed
                .powered
                .dropped_logs
                .values()
                .copied()
                .fold(0_u64, u64::saturating_add)
        );
    }
    if let Some((sensor, path)) = camera_capture
        && !faulted
    {
        progress.set("Saving the sampled camera frame…");
        let (mut capture, png) = crate::run_observation::camera::capture(&observed, &sensor)?;
        if cancel.load(Ordering::Acquire) {
            return Err("Simulation cancelled.".into());
        }
        crate::viewport::png::publish(path, &png)?;
        capture["path"] = json!(path);
        report["camera_capture"] = capture;
    }
    drop(progress);
    serde_json::to_writer(std::io::stdout(), &report).map_err(|error| error.to_string())?;
    writeln!(std::io::stdout()).map_err(|error| error.to_string())?;
    Ok(!faulted)
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use std::path::Path;

    use super::{Args, Command};

    #[test]
    fn opens_the_workbench_without_a_subcommand() {
        let empty = Args::try_parse_from(["phoxal-studio"]).unwrap();
        assert!(empty.command.is_none());
        assert!(empty.root.is_none());

        let scene = Args::try_parse_from(["phoxal-studio", "scene.xml"]).unwrap();
        assert!(scene.command.is_none());
        assert_eq!(scene.root.as_deref(), Some(Path::new("scene.xml")));
    }

    #[test]
    fn separates_subcommands_from_workbench_paths() {
        let validate = Args::try_parse_from(["phoxal-studio", "validate", "scene.xml"]).unwrap();
        assert!(validate.root.is_none());
        assert!(
            matches!(validate.command, Some(Command::Validate { root, recover: false, physical: false }) if root == Path::new("scene.xml"))
        );

        let reserved_name = Args::try_parse_from(["phoxal-studio", "--", "test"]).unwrap();
        assert!(reserved_name.command.is_none());
        assert_eq!(reserved_name.root.as_deref(), Some(Path::new("test")));

        assert!(
            Args::try_parse_from(["phoxal-studio", "scene.xml", "validate", "other.xml"]).is_err()
        );
    }
}
