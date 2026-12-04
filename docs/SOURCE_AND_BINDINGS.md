# Schema 1 source and portable APIs

This is the guide to supported source and Rust APIs during the migration.
The [v1 domain model](DOMAIN_MODEL.md) defines the target and the [implementation plan](IMPLEMENTATION.md) records the cutover order.

`phoxal_tooling::source::SourceDocument` is the sole inert reader/writer for Component, System, Behavior, Scene and Scenario source.
The host-side `phoxal-tooling` library owns source parsing and inert filesystem resolution.
The `phoxal-project` crate owns document sessions and filesystem transactions.
Studio uses the internal tooling library to emit portable Rust modules for Drivers and Scenarios.
The default portable SDK remains `no_std` plus alloc.

Component, System, Scene, Scenario and Behavior roots require `schema="1"`.
Each authored definition has a `uid` and a semantic `version`.
Studio starts new definitions at version `0.1.0`, which is also the initial version for a source entered without the attribute.
An editable copy from the Library receives a new UID, retains the starting version, and records the original UID and version as `from-uid` and `from-version`.
Both provenance attributes are required when either is present.
Semantic drafts retain source-located issues and exact authored bytes; `write` preserves comments and source formatting.
`phoxal_tooling::source::Edit` supplies typed transactions.
Solids, Joints, Attachments, included occurrences and named physical capabilities accept an optional `label` for display names.
Imported GLB and STEP Solids can declare `color_override="0.13 0.48 0.41"` to replace imported color with three sRGB channels in the range 0 to 1.
Omitting the field keeps the asset's appearance.
The override preserves imported transparency and physical material assignments, and new simulated RGB captures use the authored override.
Joints keep contact between their paired Solids by default.
Use `collide="false"` when connected Solids overlap by design or their convex colliders would make an internal axle or rotor rub.
Renaming preserves the stable `id` and physical relationships; typed capability updates preserve the existing display label.
Unlabelled capabilities use readable UI names without rewriting their identifiers or source.
`phoxal_tooling::resolution::resolve` follows explicit relative owned/external references and yields immutable source revisions, independent occurrences and provenance; it never invokes Cargo or creates a world.
An occurrence can use a local owned path, an external path, or an exact Project Library pin.
An integrated Component owns its geometry, movable Joints, and local physical capabilities.
This includes Battery, Computing, dock Charge Port, Contact Sensor, Range Sensor, Camera, Light and IMU.
A composite Component includes other Components and owns the rigid attachments between them.
It can designate the child that provides its primary body through `<primary child="base"/>`.
A composite can itself occur within another composite, and the resolver rejects reference cycles.
A System can connect typed software ports with a qualified occurrence path such as `arm/shoulder.motor.set`.
The path before the first dot identifies one Driver occurrence, and the dotted suffix selects a port on that Driver.
Two arms using the same definition can connect through separate paths such as `left_arm/shoulder.motor.set` and `right_arm/shoulder.motor.set`.
A System also owns the attachments between its included occurrences.
Assemblies include only Components, and a Scene is where independent Systems are placed.
The source reader and typed edits require Solids, Joints, exposed Joint coordinates and local physical capabilities to belong to an integrated Component.
Execution admission requires one explicit Computing Host selection for each executable System.
Every Driver, Behavior and executable Controller uses that Host.
Physical admission requires a declared target environment on the selection and validates that the Host reaches each required Driver interface.
Independent Systems in one Scene can each use their own Host.
A System can resolve its primary body through an included occurrence using `<primary child="motor"/>`.
An attachment endpoint names a Solid in an included occurrence such as `motor.solid:shaft`.
Nested occurrences use paths such as `drive.motor.solid:shaft`.
The attachment frames are relative to their respective Solids.
Studio can attach selected surfaces or save the current relative pose when the user picks both bodies from the list.
An attachment inferred from planar face contact records `method="contact"`.
An attachment inferred from an engaged cylindrical shaft and bore records `method="shaft_bore"`.
An attachment inferred from a unique seated STEP fastener fit records `method="fastener"`.
An omitted method or `method="explicit"` identifies an explicitly selected attachment.
The method records how Studio selected the body pair and does not change its mechanical behavior.
A fixed Scene occurrence uses `<anchor endpoint="primary"/>` or names an exact Solid relative to the occurrence.
For a directly placed integrated Component, a local Solid can be named as `solid:base`.
Choosing an exact anchor body leaves internal Joints free to move.
A Scene declared by a Project can place that Project's System with an owned path relative to the Scene, such as `<include id="robot" ownership="owned" path="../system.xml"/>`.
Studio saves edits to that Scene and System through the same Project journal.
Place another Project's System with `<include id="peer" ownership="external" path="../../peer/project.xml"/>` or a path to its Project directory.
The reference selects the external Project's declared System even when its startup entry is a Scene or Behavior.
The System and its owned sources are read-only in the referring Scene, and any Library dependencies still use that System's Project pins.
Multiple placements can reference the same external Project with independent occurrence identities and poses.
An optional `uid` on the reference checks the System's definition identity.
A Scenario requires a `<template path="world.scene.xml" uid="…"/>` reference to a Scene.
Author the environment, independent placements and materials in the Scene.
A Scenario declares one owned System placement with `include` and the System's exact UID.
That occurrence is its subject.
Use `override` for independent Scene participants and optional `step_ns` on the template for the trial's physics step.

`phoxal_project::DocumentSession` owns drafts, dirty state, atomic edit groups, undo/redo, stable selection and conflicts.
Linked sources require explicit Open Source.
Save is journaled and incomplete semantic drafts remain saveable.
`phoxal_project::recover` refuses to overwrite later edits.

## Project manifest

Use **New Project** from Welcome or the Project menu, choose a starting template, and provide a name and location.
Robot opens a new System in Design, Component opens a standalone Component in Design, and Behavior opens a standalone Rust starter package in Develop.
Each template writes the same schema-1 Project format and declares its initial definition.
Use **Open Project** to reopen `project.xml`.

Use **Library** to browse local catalog entries or open it from an insertion action for results appropriate to that destination.
Search matches names, categories, tags and declared capability names.
Details show the definition version and UID, the bundled origin or exact installed release, and declarations for hardware and simulation software.

A `project.xml` groups authored definitions and selects the initial definition for Studio.
Its optional `length_unit` is `m` or `mm` and affects Studio display.
Omit it to use the Application default.
A Project can own zero or one System, stored at `system.xml` in its root.
The initial definition can be the owned System or a different resource, such as a Scene or a standalone Behavior.
Paths are relative to the manifest and must resolve within its directory.
The initial entry must be listed as one of the definitions.
Each definition keeps its own UID, version, and root XML.

```xml
<project schema="1" uid="uid://swfa4qrzdd5hnxjtzmi4tgcpum" name="Scenario Basics" entry="scene.xml">
  <definition path="scene.xml"/>
  <definition path="scenario.xml"/>
  <definition path="system.xml"/>
  <definition path="components/cube/component.xml"/>
</project>
```

Open the manifest or its directory in Studio to enter the declared initial definition.
Run `phoxal-studio project inspect <project>` to list the authored paths, versions and provenance.
The `system` field identifies the owned System or is null for a standalone Project.
Run `phoxal-studio component list <project>` for the declared authored Component definitions as JSON.
Run `phoxal-studio system validate <project>` to validate the owned System and its source closure and print a JSON summary.
Run `phoxal-studio system ports <project>` to compile the saved contracts and list each port's occurrence path, direction, family, payload shape and simulation availability.
You can use those paths to wire the System before selecting its Host.
These commands default to the nearest Project above the current directory.
Run `phoxal-studio project validate <project>` to validate each listed definition and its source closure without preparing or executing a Run.

### Library dependencies

Run `phoxal-studio library fetch` to install the latest stable Git tag in the shared Library cache and print its tag and full commit.
Run `phoxal-studio project fetch <project>` to install the Project's exact Library snapshot.
The command verifies each referenced definition UID in that snapshot, reports the installed release, and preserves `project.xml`.
An installed snapshot makes that verification available offline.
For an individual release, use `library fetch --tag v1.0.0 --commit <commit>`.
Use `--repository` to select a different Git remote or an existing local Git repository for development.
Each revision retains its own snapshot under `~/.phoxal/cache/library`.
Studio opens cached definitions read-only.

Use `phoxal-studio library search "hub motor" --kind component` to find definitions by name, category, tag, path, or UID.
Use `phoxal-studio library inspect <uid> <version>` to read an exact definition, its source path, and the release tag and commit needed for a Project pin.
Both commands work offline and use the newest installed stable release by default.
Pass `--tag <tag> --commit <commit>` to select an older or otherwise ambiguous installed snapshot.
With an empty cache, discovery uses the built-in Library shipped with Studio or present in the development checkout.
Use `--builtin` to select it explicitly.
Built-in results have no release tag or commit, so use an installed snapshot when declaring a Git pin.

Declare one Library snapshot in `project.xml` with the release tag and full Git commit returned by fetch.
Declare dependency aliases by definition UID inside that snapshot.
Reference the alias from a System or Scene occurrence.
For example, a Project could declare the following dependency.

```xml
<library release="v1.1.0" commit="545ad85d6212e482abcc57496f45660073e29914">
  <dependency id="motor" uid="uid://5xznrh2synb5jnc4vguhojdpha"/>
</library>
```

```xml
<include id="left-motor" ownership="library" dependency="motor"/>
```

`project inspect` lists the snapshot and its declared aliases, and `project validate` checks their availability and identities.
The Project Library browser uses the pinned snapshot when present.
A Project without a pin can add a definition from the newest installed stable release, creating the snapshot declaration.
Install a replacement snapshot separately with `library fetch`.
Review it in Project Settings or run `project update-library --tag <tag> --commit <commit>`.
The review lists resolved dependency identities and their published versions.
Choose **Update Library** in Studio or add `--apply` in the CLI after reviewing the changes.
The journal changes the snapshot only after validating the saved source closure and assembly relationships.
The definition versions come from the snapshot and remain visible in Library inspection.
Run preparation captures the Project manifest alongside the resolved definition sources.

Rust packages prepared by Studio can also depend on a Cargo package in the Project's Library snapshot.
Use the official Library Git URL and the Cargo package name in the declaration.

```toml
[dependencies]
reserve = { package = "phoxal-battery-reserve", git = "https://github.com/phoxal/library.git" }
```

Studio uses the exact Project pin when preparing the Rust package and resolves it to the same installed or bundled source as the XML references.
An explicit `rev` must match the Project pin.
Studio keeps the authored manifest and reference usable across Project pin updates when it inherits the revision.
Release archives include the resolved Cargo package and its local dependency closure for offline reuse.

A Scenario can link a reusable Scene with `<template dependency="environment" uid="uid://…"/>`.
The dependency ID is declared in the same Project Library snapshot as other reusable definitions.
For an ordinary authored Scene file, use `path` instead of `dependency`.
An optional `step_ns` applies to this Scenario and preserves the original Scene.
Inside a Project, declare the Scenario in `project.xml` and place that Project's root System.
A standalone Scenario package places an explicit local System inside the package.
The Scene can place an independent occurrence of the same System under a different ID.
**Create Scenario** from the saved Project System and `project create-scenario --name <name>` save the initial Scenario and companion Scene in `scenarios/<folder>`.
The journal registers the Scenario and keeps the Project's startup definition and Library snapshot.
From a Project System's **Try** preview, **Save as Scenario** offers the same Project's Scenarios folder.
It preserves the subject pose and anchor, saves the preview environment in a companion Scene and refers to the existing System by its path and UID.
The grouped `set_scenario_subject_placement` edit changes the trial's owned System occurrence by ID.
Supply its world position in metres, unit quaternion in XYZW order and either `free` or `fixed_primary` placement.
The fixed option anchors the System's resolved primary Solid at the supplied pose.

```xml
<include id="robot" ownership="owned" path="../../system.xml"
         uid="uid://ltdakkozvrhyln6clsvxcdxeiy" position="0 0 0.1"/>
```

Use `project create-from-system <uid> --tag <tag> --commit <commit> --name <name> --destination <folder>` to start an editable Project from an installed System.
The copy includes manifest-declared Scenarios whose subject is that System and their local Scene closures.
Independent shared Scenes resolve through the new Project's exact Library snapshot.
The copy retains the System's authored relationships and records its provenance.
Its references to external Library definitions use that snapshot, while its authored owned definitions have fresh identities.

## Bill of materials

The derived System bill of materials counts integrated Component occurrences and expands composites.
An integrated Component can declare optional procurement details in its own source.

```xml
<procurement kind="purchased" manufacturer="Waveshare" part_number="DDSM115"
             product_url="https://www.waveshare.com/ddsm115.htm"/>
<procurement kind="manufactured" material="PETG"/>
```

Choose one record per Component.
The classification is required when the record is present.
Product details and manufacturing material are optional.
The bill of materials keeps manufacturing material separate from the physical material used by the simulation model.
Use the System menu or `system bom` to read the report.

## Driver workspaces

Driver workspaces belong to integrated Components and use `driver/Cargo.toml` beside `component.xml`.
In Develop, **Add Driver…** creates the workspace with a shared root API package, a hardware package, and a runnable simulation.
The containing System selects the Host and can override Driver configuration for each Component occurrence.
Choose **Blank Driver** for an empty simulation callback or **Heartbeat example** for a configurable log and event driven by logical time.
The hardware package exposes the shared API so you can add the device implementation.
The starter simulation packages export a public `Simulation` type that implements `phoxal::driver::Driver`.
Studio links the original simulation package and supplies the captured resource table.
Simulation builds use the shared API and optional simulation package, including dependencies inherited from the workspace manifest.
Hardware-only files and dependencies stay outside the simulation input set.
Use SDK capability handles such as `Light::binding("left")` to refer to captured physical capabilities.
Open Code uses the authored workspace.

### Component simulation providers

Use a `simulation` element in `component.xml` to map named Driver ports to local capabilities.
The workspace contains the shared API and hardware packages, with an optional simulation member for custom ports.
Each listed provider owns one public leaf.

```xml
<simulation>
  <map_light port="light.set" targets="left center right"/>
  <map_button port="button.pressed" target="switch"/>
  <map_rotational_actuator port="motor.velocity" target="shaft"/>
  <map_rotational_encoder port="encoder.state" target="shaft"/>
  <map_battery port="battery.state"/>
  <map_rgb_camera port="rgb.frame" target="color"/>
  <map_depth_camera port="depth.frame" target="range"/>
  <custom_port port="health.state"/>
</simulation>
```

The shared API exports `Ports` with a public field at the given path.
`map_light` binds a `CommandIn<SetLight>` to one or more local Lights for one-shot delivery.
For `delivery="continuous"`, the Rust port uses `ContinuousCommandIn<SetLight>`.
Its default delivery accepts discrete requests and applies each admitted `effect_ms` window without latching the light.
Use `delivery="continuous"` to replace the current demand with new samples on the same Command port.
Publish that setting with `CommandOut::set_for` and refresh it while needed.
For either mode, the window starts at the command publication and ends at the earlier of `effect_ms` or the originating command's exclusive validity deadline.
Simulation also enforces its callback authority, and the Development Host bounds the output by the active test and restores the configured safe GPIO value independently.
`map_button` publishes a paired binary Contact sensor through a `StateOut<ButtonState>` from `phoxal::capabilities::button`.
It preserves the contact measurement's sample time and validity deadline.
`map_rotational_actuator` binds a `ContinuousCommandIn<SetVelocity>` to a local rotational Joint with a velocity servo.
Publish a target with `CommandOut::set_for` and a logical duration.
A zero velocity target requests braking during its lease.
On expiry the servo loses authority, and the assembly's passive mechanics determine subsequent motion.
The Run applies the target only over complete physics steps inside the original command lifetime.
`map_rotational_encoder` publishes a local rotational Joint's `StateOut<EncoderState>` with its sampled angle in radians and signed velocity in radians per second.
The configured position model acts on angle, and velocity uses the simulated axis speed at the same capture boundary.
The simulated angle starts from the Joint coordinate in the interval `[-π, π)` before applying the configured model.
Both share the Encoder's power, sample period, delivery delay, and freshness configuration.
Button and Encoder providers publish each admitted physical sample once and preserve its capture time and deadline.
`map_battery` publishes the energy, power draw, and charging state of the resolved supply serving that Component through `StateOut<BatteryState>`.
Its reading is acquired at the Driver boundary and stays fresh for one Driver period plus one physics step, which allows staged delivery.
The [Battery Reserve Behavior](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/behaviors/battery-reserve/README.md) consumes this State and publishes a Normal, Reserve, or Unavailable classification.
The Controlled Rover uses that result to limit motion, and the Native Camera System publishes it for inspection through its Controller.
`map_vacuum_command` and `map_vacuum_state` bind the two leaves of `VacuumServer` to a local Vacuum capability.
`map_rgb_camera` and `map_depth_camera` bind matching local cameras to typed `CameraOut` endpoints.
Programs read the latest immutable pixels, intrinsics, and physical capture time through `CameraIn::latest` on the same Host.
The [Depth Obstacle Behavior](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/behaviors/depth-obstacle/README.md) classifies a configured distance threshold from a bounded set of central samples and reports unavailable when the frame is stale or contains too few valid samples.
Use native Hosts for resolutions above the portable camera budget.
Scenario ports can observe typed detections and Battery State through the System's Controller.
Each public leaf needs one provider.
Each driven Light or rotational actuator admits one mapping.
`phoxal-studio check component.xml` checks the selected provider and the Rust contract without running the Component.
The Light Strip System exports the mapped `SetLight` Command through its Controller.
The Light Strip Panel Scenario drives three emitters and observes Controller State and Events alongside the physical outputs in the Scene. [Light Strip Panel](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/light-strip/README.md#test-public-controller-ports)
The [Button-controlled indicator](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/button-indicator/README.md) connects a Component State output to a Behavior and routes the resulting Command back into the Component.
The [motor and Encoder example](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/motor-encoder/README.md) exercises velocity, expiry, braking, and reverse motion.

Declare a `custom_port` for every endpoint implemented by the simulation member.
The member exports a public `Simulation` that implements `phoxal::simulation::Provider`.
Its associated `Ports` struct contains those leaves with the same paths and exact Rust types as the shared API.
Studio checks coverage and binds the custom projection to its assigned ports.
The custom provider and declarative mappings run in the same Driver callback with captured physical measurements.
Mapped actuators stay under the authority of their declarative providers.
The motor bench uses custom power diagnostics alongside its mapped motor and Encoder.

### Physical interfaces and Driver placement

Components declare USB, RS485, Ethernet, or GPIO interfaces.
A Host Component records the native target OS, architecture, base environment, and Rust target triple on its Computing capability.
Use `host` on a local interface to associate it with that capability.
USB ports have a `host` or `device` role.

```xml
<computing id="board" profile="phoxal.virtual.v1" os="linux" arch="aarch64" environment="ubuntu-24-04" rust_target="aarch64-unknown-linux-gnu"/>
<interface id="usb" kind="usb" role="host" host="board"/>
```

A USB-to-RS485 adapter is an ordinary Component with two interfaces and an internal route.
Other Components can use internal routes to represent connectivity through a hub or switch.

```xml
<interface id="usb" kind="usb" role="device"/>
<interface id="bus" kind="rs485"/>
<interface_route id="converter" from="usb" to="bus"/>
```

A motor Component declares its requirements by putting `hardware_requirement` children inside `driver`.
Each requirement names a local interface and its kind.

```xml
<interface id="serial" kind="rs485"/>
<driver manifest="driver/Cargo.toml" tick_ns="10000000" memory_bytes="65536" fuel_per_callback="1000000">
  <hardware_requirement id="bus" interface="serial" kind="rs485"/>
</driver>
```

A System connects the public interfaces of its Component occurrences.
Use a slash-separated occurrence path to select an interface inside a composite Component.
Each connector keeps its own allocation even when two occurrences share the same Component definition.

```xml
<wire id="usb_cable" from="computer.usb" to="drive/adapter.usb"/>
<wire id="drive_bus" from="drive/adapter.bus" to="arm/shoulder_motor.serial"/>
```

The resolver checks matching wire kinds, USB roles, one cable per USB, Ethernet, or GPIO port, and shared RS485 segments.
Use `phoxal-studio validate system.xml --physical` to report Driver placements and target environments.
Use `phoxal-studio check system.xml --physical` to run Cargo checks on the original hardware members for those Rust targets.
Install the declared Rust targets in the toolchain used to launch Studio before checking.
The check compares the compiler's target OS and architecture to the Host declaration.
Repeated occurrences that select the same package, Rust target, OS, and architecture share one check.
Every declared hardware requirement must reach the System's selected Host.
Ordinary validation checks the topology and allows unconnected Components for reuse.
Target environment provisioning, linking, peripheral identity on a running machine, GPIO modes, bus addressing, and resource admission belong to physical hardware testing.

### System Host

Choose the Computing capability once in the containing System.
In Studio, open the System's **Develop** workspace and choose its **Host**.
The same selection can be authored in schema 1 source.

```xml
<host component="electronics/computing" computing="computer"/>
```

The Component path is relative to the System and names one occurrence of an integrated Component.
The Computing object ID names the capability within that Component.
Every Driver, Behavior and executable Controller in the System runs on this Host.
The selection can follow a qualified path through composite Components.
Hardware checks require a concrete physical environment on the selected Computing capability and validate that it reaches every wired Driver requirement.
For managed Linux simulation, the catalog Jetson `jetson-linux` target selects the Ubuntu 24.04 ARM64 CPU builder and runtime.
For Raspberry Pi 2B, Studio cross-compiles against Raspberry Pi OS Trixie ARM32 and runs the application with ARM32 emulation.
Use [environment-specific Cargo requirements](WORKBENCH.md#current-cli-workflows) when a package needs different native libraries or versions on the System Host and the managed Scenario runner.
For standalone executable Components, **Try** builds a temporary System with the original Component and its single compatible Computing capability.
When creating a Scenario from a Component, Studio creates an owned System with a link to that Component.
Choose its Host in Develop when its Computing selection needs review.
Standalone Driver authoring and Rust checks require no System Host.
Resource requirements, providers and System resource assignments connect charging storage.

### System Behaviors, Controllers, and connections

System connections address local Behaviors and Controllers and Drivers on Component occurrences.
The System addresses constituent Component occurrences through stable paths and owns all software connections.
Schema 1 validation rejects scalar System `<api>` aliases and Scene `<input>` mappings.
A reusable Behavior has its own `behavior.xml` beside its authored `Cargo.toml`.
Its `entry` names the public Rust type implementing the SDK's Behavior contract.
List the definition in `project.xml` alongside the other authored definitions.
A System names a Behavior definition with a declaring-file-relative path or a Project Library dependency alias.
Each occurrence has independent settings, port connections and runtime state.
In Develop, choose **Behavior → Create Behavior…** and enter a name for an owned starter package.
For an untitled System, Studio opens **First Save** to choose its location before creating the Behavior.
Studio places `behavior.xml`, `Cargo.toml`, and `src/lib.rs` in a new folder under the System package's `behaviors/` directory.
The starter uses a versioned Phoxal SDK dependency in its own Cargo package.
Studio saves the files and System attachment in one transaction.
Use **Open Code** to edit the new package in your configured editor.
Undo removes the Behavior occurrence from the System and keeps the package files on disk.

Choose **Behavior → From Project…** to add another occurrence of a declared Behavior, or **From Library…** to reuse a Library package.
A standalone System offers **From File…** to select a local `behavior.xml`.
Use **Validate** in Develop to discover the current Rust ports.
Drag an output to an input in the graph, or open the connection form from the table.
Review the qualified endpoints and choose **Connect** after the compatibility check succeeds.
Select an existing connection to edit or remove it in the Inspector.
These actions use the normal source Undo history.
Use `phoxal-studio check behavior.xml` to compile-check the declared Rust entry.

```xml
<behavior schema="1" uid="uid://sosqbvyifbiobfd3hjxnxkoene" version="0.1.0" name="Indicator" entry="Indicator"/>
```

```xml
<behavior id="indicator" path="behaviors/indicator/behavior.xml"/>
```

A System can declare a Controller entirely in XML.
Declare their public names and internal targets in the System.

```xml
<controller>
  <export_port port="drive" target="motion.drive"/>
  <export_port port="odometry" target="odometry.estimate"/>
  <export_port port="left_encoder" target="left.encoder.state"/>
</controller>
```

Every export names a distinct leaf port on a local Behavior or a Component Driver in the System.
The exported endpoint keeps its direction, payload, lifetime, and cardinality.
Capture resolves the route to its owning program before execution.
System connections and Scenario readers and writers use the same endpoint.
Declare an executable Controller with an `entry` and ordinary Rust public ports when the public interface needs its own logic.

```xml
<behavior id="blinker" path="behaviors/blinker/behavior.xml"/>
<connection id="blink_light" from="blinker.light.set" to="emitters.light.set"/>
```

Each endpoint names the local program or Component occurrence path, followed by its Rust fields.
A receiver admits one producer.
A Command output has one destination.
State and Event outputs can connect to multiple receivers.
Use `phoxal-studio check path/to/system.xml` to validate direction and communication kind against the original Rust packages.
Endpoints using the same Rust payload type connect directly.
For independently declared payloads, confirm that the data has the same meaning and add a revision pin in the System connection.
Set `confirmation="0"` to ask the check for the current revision, then record the decimal value shown in the diagnostic after reviewing the contracts.
An incompatible schema requires an explicit transformation Behavior.
A changed declaration invalidates its previous confirmation.
The check links the original packages without invoking their Behaviors.
Run preparation compiles the same port checks into the captured Host application.
The runtime supports links from Behaviors and Controllers to other programs and mapped Components on the same Host.
Periodic callbacks use `#[phoxal::step(hz = 2)]`, and input callbacks use a port path such as `#[phoxal::on(sensor.pressed)]`.
Both accept synchronous or async methods with `&mut self` and an optional `&phoxal::behavior::Context`.
Messages become visible at a strictly later Run boundary.
A suspended future resumes after a wake on a later logical tick.
The callback context keeps its start time, and publications are stamped at the boundary when they are staged.
Each instance runs one callback at a time, with up to eight pending triggers and a one-second logical deadline from trigger admission.
On deadline or queue overflow the Host reports a fault and cancels its callbacks.

A Behavior can declare settings using `#[phoxal::settings]` on a named Rust struct.
Fields require values unless their Rust declaration supplies a Serde default.
Use `#[phoxal::configuration]` for a settings record with typed quantities, initial values and ranges.
Specify manual overrides as JSON values in the owning Behavior or Controller declaration.
Use **Operating settings** in Develop to add, edit or remove a setting on the System and choose its value source.

```xml
<behavior id="detector" path="behaviors/detector/behavior.xml">
  <setting name="model_path" value='"models/litter.onnx"'/>
  <setting name="confidence" value="0.75"/>
</behavior>
```

Design-linked settings resolve a length in metres from an included Solid addressed relative to its System.
Use the corresponding public Rust `Displacement` field so the generated application can check the selected quantity type.
Select a CAD parameter by name, the radius of a primitive cylinder, or the distance between two Solid origins in the authored initial assembly.

```xml
<setting name="stock_thickness" solid="frame.solid:base" parameter="thickness"/>
<setting name="wheel_radius" measure="cylinder_radius" solid="left.solid:wheel"/>
<setting name="track_width" measure="origin_distance" a="left.solid:wheel" b="right.solid:wheel"/>
```

Use one source per setting.
Missing reference targets or incompatible geometry fail source validation and preparation.
Use a manual value when a measured or calibrated dimension differs from the design.
Studio captures the overrides, checks them against the Rust type during Run preparation, and supplies the resulting settings to `new(ports, settings)` at Boot.
An invalid setting or constructor failure identifies the program and its diagnostic.
One-shot commands and Events use queues of up to eight messages of at most 4 KiB each.
Event fan-out admits all deliveries together or returns a capacity error.
State and continuous commands retain the latest visible publication until it expires or is replaced.
Use `send_for`, `set_for`, or `publish_for` to declare a duration in logical time.
`send` and `publish` use a one-second default in the captured runtime.
An ordinary dispatcher calls `try_recv_command` or `latest`, then `forward` to preserve the original command expiry and generation.
Reset constructs fresh Host applications with fresh queues.
Old-generation commands are rejected at the boundary.
A connected Component Command belongs to its single producer.
Typed links stay within one System and its selected Host.
The Studio connection editor for semantic confirmation remains open.

A System can declare one Controller at `controller/Cargo.toml`.
The Controller uses the Behavior macro and places the port group it exposes in the Rust field `public`.
Declare fields used by the external Cargo check as `pub` in Rust.
The System boundary exposes the contents of the `public` group.
The light panel exposes a `SetLight` command at `panel.set` and publishes the requested setting in State and Events.
The Controller's owning System connects its internal ports, such as `control.emitters.set`.
The light-strip Controller forwards the admitted command envelope so the emitters observe the original deadline.
Scenarios can send commands and observe State and Events through an independent Scene System's Controller.
Operator access remains separate qualification work.

### Check a System's software

After applying the System's software edits, choose **Validate** in Develop.
The check reads the applied System and linked definitions from the open source session, including applied edits awaiting Save.
It uses the same Rust contract compiler as the CLI's System port check to validate declared Behavior and Controller entries, exported ports, and typed connections against the selected Rust packages.
Choose **Cancel** to stop an active check.
Develop retains the last bounded Cargo diagnostics and indicates when those diagnostics refer to older authored source.
Run the check again after changing Rust outside Studio to refresh those diagnostics.
Review the selected Host separately and use **Play** or a Scenario to exercise the resulting application.

### Scenario port connections

Declare the Scenario ports with `#[phoxal::ports]` and register them with `#[phoxal::scenario(ports = Ports)]`.
Use a schema-1 connection for each Scenario port and prefix its side of the connection with `scenario.`.

```xml
<connection id="set_panel" from="scenario.panel.set" to="strip.set"/>
<connection id="sample_requested" from="strip.requested" to="scenario.requested"/>
<connection id="observe_received" from="strip.received" to="scenario.received"/>
```

The other side names an independent Scene System followed by a port from its Controller's public group.
Typed Controller ports are the Scenario's application boundary.
The generated `world` module separately provides handles to physical observations and interventions.
In the callback, `world::ports(ctx).panel.set.send(SetLight { on: true, effect_ms: 100 })?` stages one typed request.
Acquire port bindings again on each callback because a binding belongs to that logical boundary.
Scenario preparation checks port direction, kind, and exact Rust payload type.
The Run records whether the Host staged the command for delivery and the Scenario can separately assert the physical outcome.
Read State with `latest()` and take an Event with `try_recv()`.
The first read requests a sample across a logical boundary.
Subsequent State reads return the latest received publication with its original timestamp until its deadline.
A Scenario command retains its original lifetime while crossing into the Run.
The Rover drive Scenario refreshes a continuous Command, observes the Controller's published target, and asserts measured chassis displacement. [Controlled Rover Scenario](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/controlled-rover/tests/drive/src/lib.rs)
Each Event connection has its own eight-packet queue in publication order.
A slow Event reader retains earlier publications until it consumes them, and a full queue rejects further publication across the whole fan-out.
The Run services up to one observation request per physics boundary and retains typed observations for the Scenario to use in assertions.

### Standalone programs

A Driver declares its entry with `#[phoxal::driver]` on its crate-root `impl Driver`.
The attribute provides the `physical` module with typed handles for the Component's captured capabilities and the System's resolved supply.
A Scenario declares its entry with `#[phoxal::scenario]` on a crate-root async function.
The attribute provides the `world` module for the resolved Scenario.
Managed execution gives the authored Scenario test program its own virtual ARM64 Linux environment.
Each executable System uses its own environment for its exact supported virtual, Jetson Orin, or Raspberry Pi 2B Host.
The Scenario sends Commands through the captured Controller ports over the bounded test protocol.
Reports identify the execution target and record Host faults with their logical time and occurrence.
Studio and the CLI generate both kinds of bindings under `target/phoxal` in the prepared Cargo package in the build cache.
Authored Cargo manifests declare `phoxal` with the exact alpha version.
Studio supplies the SDK from its bundle or its pinned Git dependency during local development.
An extracted release that carries an SDK uses its captured versioned SDK and companion macros for its Project builds.
Set `PHOXAL_SDK_ROOT` to use a specific SDK checkout.
Set `PHOXAL_BUILD_CACHE` to override the default `~/.phoxal/cache/build` location.
Keep generated bindings out of the authored package.

For a named Cargo registry, make its configuration available to Studio through Cargo's user configuration or environment.
Studio runs Cargo from the prepared build cache.
Programs linked into one generated System application must share a compatible SDK resolution.

Use **Open Code** to open standalone authored Rust in the prepared project and refresh the IDE's bindings after XML changes.
Run `phoxal-studio check path/to/system.xml` or `phoxal-studio check path/to/scenario.xml` to check a program associated with XML.
Run `phoxal-studio check path/to/driver/Cargo.toml --driver-mode simulation` to select the simulation member directly.
Capture checks the native protocol, captured source digest and Rust metadata before admitting execution.

Custom Drivers declare typed ports for application communication.
Use `#[phoxal::api]` for Driver configuration, read-only diagnostic queries and callback events.
Send application commands through typed Command ports and observe application state and events through State and Event ports.

Captured configuration uses a Rust type with named public quantity fields, explicit ranges and typed initial values:

```rust,ignore
#[phoxal::configuration]
pub struct Settings {
    #[range(0.01, 3600.0)]
    #[initial(Seconds(1.0))]
    pub heartbeat_period: Seconds,
}

#[phoxal::api(configuration = Settings)]
impl MotorDriver {
    fn configure(&mut self, settings: Settings) -> Result<(), Error> {
        self.heartbeat_period = settings.heartbeat_period;
        Ok(())
    }
}
```

Generation supplies the type identity, units, ranges, defaults and checked construction.
The private `configure` method applies captured values once before `Driver::initialize` for each independent instance.
For `phoxal::hardware::Provider` and `phoxal::simulation::Provider`, declare the shared type with `type Settings = Settings;` and receive the resolved values directly in `Provider::new`.
Use `type Settings = ();` for a Provider with no configuration.
Physical compile checks verify the constructor and typed ports, and cold preparation validates captured values before the Development Host grants execution authority.
An optional Driver `<configuration type="…">` stores named `<value name="heartbeat_period" si="0.02" unit="s"/>` overrides.
The System can set different values for each occurrence of that Driver by naming the containing Component path.
Fields missing from the occurrence override retain the Component default or the Rust default.
In Develop, open **Settings…** on a Component Driver to read the portable Rust contract and edit that occurrence in the System.

```xml
<driver_configuration component="left_arm/shoulder" type="arm_motor::Settings">
  <value name="heartbeat_period" si="0.02" unit="s"/>
</driver_configuration>
```

Another occurrence can use the same Component source with a different value.
Resolution requires an exact path to an integrated Component with a Driver.
Preparation validates those overrides against the freshly compiled Rust metadata and fills omitted fields from Rust defaults.
Wrong type, unknown/duplicate field, wrong unit, nonfinite value and out-of-range value reject preparation rather than falling back silently.
Studio's source form uses checked compiled metadata, labels old metadata as advisory, and can receive fresh metadata even when obsolete authored values prevent admission.
Opening source never builds code.
Applying a configuration is one undoable source transaction; Save & Restart captures it, while Reset keeps the previous captured values and creates fresh instance generations.

Declare Driver diagnostic events as Rust types with bounded quantity fields and list them on their owning API.

```rust,ignore
#[phoxal::event]
pub struct Heartbeat {
    #[range(0.0, 1_000_000_000_000.0)]
    pub elapsed: Seconds,
}

#[phoxal::api(events = [Heartbeat])]
impl MotorDriver {}
```

`Context::emit` stages a declared event in the callback's copied effect batch.
The portable adapter and native worker both validate its declared identity, field count, units and numeric bounds before admitting any of that callback's effects.
Physical requests and emitted events share a 64-effect callback bound.
Ignoring an overflow, undeclared event or invalid value still faults the Host and discards the callback batch.
The Scene worker makes emitted events eligible at the following logical boundary.
Captured observation retains the latest 256 Driver events with a dropped-history counter, Driver/Host identity and Run/Host generations.
Native inspection filters by the selected subtree and presents fields with their Rust-declared units.
For authored application delivery, connect typed `EventOut` and `EventIn` ports within the System.

A typed handle grants no authority.
The current `phoxal::driver` adapter checks copied request identity and declared typed resources; Studio validates raw effects again against captured occurrence, capability type, bounds and power.
The generated native Host application links one factory per assigned occurrence and runs it through the SDK Driver adapter.
Studio supervises each Host application through a bounded private transport.
Reply admission validates callback identity and the entire submitted effect batch.
An application that stalls, exits or submits an invalid reply loses its admitted effects and command authority.
Colocated Drivers share the Host fault boundary and independently placed Systems keep their own execution state.
Use the [feature testing guide](TESTING.md) to verify changes to preparation, isolation, or Run recovery.


## Bounded Driver logs

`Context::log(level, message)` stages a copied callback effect with Debug, Info, Warning or Error severity.
A callback may emit at most 32 records, each at most 512 bytes and without NUL; exceeding those bounds poisons the callback and faults its Host even if user code ignores the returned error.
The native adapter validates the complete callback effect batch before retaining any log record.
Only the adapter supplies occurrence, source Driver/Host slot, exact captured Run/configuration identity, Host generation, callback sequence and logical timestamp.
User log text cannot forge those fields and never becomes a Studio/build diagnostic.

The current Run retains the latest 256 records, with saturating dropped-record counters by producing occurrence.
System inspection aggregate their actual subtree; selection filters both retained records and loss counters by occurrence prefix.
The panel labels how many of the retained records are shown and exposes captured provenance without rereading mutable source.
A fault or Stop retains diagnostic logs with their original identity; Reset/Restart starts fresh history and counters under a fresh Run identity/generation.
No log reader can backpressure a valid producing callback or create new command authority.

## Physical material assignment

Declare `physical_material` on the owning System or Scene.
Use an ordinary local ID and a display name.
Density is positive in kg/m³, friction is 0 through 4, and restitution is 0 through 1.
Omitted definition quantities use the defaults shown in Studio.
An explicit assignment resolves in its own source definition.
A Solid or Ground with no assignment uses the built-in Default, which provides generic simulation values.
A Scenario uses its Scene's ground and solver.
During a Run, select **Environment** in captured Structure to see applied gravity, ground friction and the logical tick of the last change to each.

```xml
<physical_material id="rubber" name="Rubber" density="1100" friction="1.10" restitution="0"
                   provenance="Illustrative test value"/>
<solid id="wheel" geometry="cylinder" radius="0.07" length="0.02" physical_material="rubber"/>
```

Use the same `physical_material` attribute on `material_region`, `collision_cylinder` or `environment`.
A GLB region with no `material_region` record inherits its Solid material.
A `material_region` record requires a local material reference.
A `collision_cylinder` with no material reference also inherits its Solid material.
`material_region` maps a GLB material name on either a compound Solid or a fixed triangle mesh.
An imported Solid with `collider="cylinders"` uses manual mass and one or more `collision_cylinder` declarations.
For example, `<collision_cylinder region="Tread" radius="0.05" min_z="0.022" max_z="0.051" physical_material="rubber"/>` defines a contact proxy centered on the Solid's Z axis.
Adjacent cylinders can share an end plane.
Use **Solid → Physics** to select the collision shape, material and mass policy.
Named regions show their own material or the inherited Solid material.
Changing from Calculated to Manual copies the calculated mass, center and inertia when available.
For one closed STEP solid with a uniform material, omit `mass`, `center`, and `inertia` to derive them from the source geometry and selected material.
Use **Structure → Materials** to review the local definitions and their assignments.
Studio stores the bundled preset's ID in the optional `preset` attribute so unchanged presets can be reused after reopening.
Ground uses friction and restitution.
Set **Physics step** under **Structure → Environment**.
Scenes created for a passive Scenario start at 12 ms per step.
Other new Scenes start at 2 ms.
The editor displays milliseconds and stores an exact integer `step_ns` from 100,000 through 100,000,000.
A Scenario inherits the Scene's step and can set its own `step_ns` on the `template` element.
Driver tick and sensor sampling periods must be whole multiples of the effective step.
Viewport **Fast** playback advances each logical boundary as soon as the workload permits, independently of rendering.
Background and CLI tests run as soon as the next logical boundary can execute.

## Dynamics and solver

Solids accept optional `linear_damping` and `angular_damping` in s⁻¹.
Both default to zero.
Use **Structure → System mechanics** or set `self_collision="off"` on a System to suppress contacts inside each occurrence, including its nested bodies.
Independent occurrences and ground continue to interact normally.
The default `authored` policy uses each Joint or Attachment's contact setting.

Rotational and Linear Joints accept `<mechanics rest="0.04" stiffness="14" damping="0.42" max_effort="3"/>`.
`friction` adds bounded dry resistance.
`stop_margin` and `stop_stiffness` add compliant stops inside authored hard limits.
Distinguish force, position and linear stiffness units from torque, radians and rotational stiffness.
The [Spring carriage example](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/motion-and-contact/passive-mechanics/README.md) combines passive mechanics with a powered Encoder.

Actuation may contain `<motor_response stall_effort="2" no_load_speed="20" effort_rate="10"/>`.
The model tapers effort in the motoring direction as speed approaches no-load speed.
Set both `rated_speed` and `rated_effort` to pass through a measured intermediate point.
Those values use the same motor-side units as `no_load_speed` and `stall_effort`.
Optional `stall_loss_w` on `<actuation>` sets electrical loss at stall effort above idle and mechanical work, scaled quadratically down to zero at zero effort.
With an ideal motor, maximum effort is the reference stall effort.
The optional rate caps a rise in effort, while a zero or expired command stops applying effort immediately.
The existing speed, power and authority boundaries still constrain the applied effort.

The world accepts `solver="standard"` or `solver="high"`.
Standard uses 4 solver iterations and 1 CCD substep.
High uses 8 iterations and up to 4 CCD substeps.
Both keep the authored logical timestep and the same Driver and sensor scheduling rules.
The Scenario report records the captured solver profile.

## Batteries and System power

In Studio, include a battery pack from the Library and attach its case to the assembly, or author a Battery on an integrated Component.
The pack's Solids contribute mass and inertia.
To model storage built into a chassis, add an **Integrated Battery** capability to a Solid.
The System's Resources show the resolved supply and its capacity and output limit when a Battery is present.
Open the installed pack’s occurrence to change starting charge or usable capacity if its Battery enables per-installation configuration.

Schema 1 derives each System's simulation supply from the Battery capabilities in its Component occurrences.
One Battery anywhere under the System supplies its modeled physical and Computing loads automatically, including across nested composites.
Several Battery occurrences make the System ambiguous and prevent simulation capture.
Schema 1 rejects explicit `<power>` on a System and the retired `shared` and `child` power attributes.
A standalone integrated Component can use `<power battery="cell"/>` to select local storage or `<power inherit="true"/>` to leave its standalone supply unselected.
Each System placed in a Scene resolves and accounts for its own supply.
A Dock uses its System's Battery by default, and explicit `battery="cell"` or `storage="integrated"` still resolves to an actual Battery.

A System with modeled loads and zero Battery capabilities uses unmodeled external simulation power.
Studio identifies the supply in Resources and Run inspection, and CLI Run and Scenario capture warnings identify the affected System.
Per-capability power limits, callback fuel and timing still apply.
Battery charge, remaining runtime and dock storage require a modeled Battery.
Simulation supply resolution is separate from physical Host and peripheral admission.

A Battery owns `capacity_j`, `initial_j`, `max_w` and nominal `voltage`.
The optional `body` identifies the local Solid that represents the Battery.
An integrated Component can opt its Battery into occurrence settings with `configurable="true"`.
An inclusion can then contain `<parameter name="battery_charge" value="0.5"/>` and `<parameter name="battery_capacity_j" value="72000"/>`.
An omitted starting charge uses the source charge fraction, including when usable capacity is overridden.
The overrides remain on the occurrence and preserve its pack definition and physical properties.
Explicit dock storage uses typed assignments.

At each logical step, powered electronics and Computing incur their modeled baseline and active loads.
Motors consume useful work adjusted for efficiency and any configured quadratic stall loss, bounded by their own output and by the modeled Battery budget where present.
Peak load above the battery’s output raises a warning.
Startup requires enough output for the modeled continuous loads.
Run inspection reports charge, last-step draw, dock input and an estimate based on recent net draw.

Every generated Driver binding has a read-only `battery` handle for its System’s resolved supply.
It returns the remaining and rated energy in joules, charge fraction, last completed step’s consumption in watts, and whether the battery received charge.
The sample timestamp uses logical time.
External simulation power, an absent supply or physical hardware without qualified battery telemetry reports `Validity::Unavailable`.

```rust
let reading = physical::Bindings::default().battery.read(ctx);
if let Some(battery) = reading.value {
    if battery.charge_fraction < 0.2 {
        // Limit consumption or request charging.
    }
}
```

## Binary ContactSensor

An integrated Component may declare `<contact_sensor id="touch" body="housing" period_ns="10000000" freshness_ns="20000000" power_w="0.01"/>` on an eligible local Solid.
Set `against="plunger"` to restrict the reading to contact with that second local Solid.
The pair can collide when its owning System has `self_collision="off"`, subject to explicit Joint collision settings.
The generated `physical::Bindings::default().contact_touch.read(ctx)` returns `Measurement<bool>` with its logical sampling time and validity.
The binary reading requires a geometric contact at the solved boundary, within a 1 µm tolerance.
Predictive pairs may apply solver impulses across a gap and remain visible in Run inspection.
The sensor exposes neither the other body’s identity nor simulator handles.
The captured simulation supply covers its continuous declared demand, including zero-watt configurations that still require an available supply.
Sampling periods must be positive multiples of the Scene step and freshness must cover a sample period.
Missing power, depletion and expiry remove the numeric/binary value while preserving diagnostic sampling time.
Physical restoration permits later samples but cannot restart retired Driver authority.
A fabricated or wrong-kind binding poisons the callback through the existing authority checks.

Contact samples remain Unavailable until a completed physics collision solve exists; startup does not fabricate a clear contact reading.

## Physical Button

Compose a switch from a Linear Joint with a passive spring and a binary Contact sensor paired to the contact pad.
Map that sensor to the Button port with `map_button`.
See the [Button-controlled indicator](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/button-indicator/README.md) for a complete example.

## Charging-storage composition

Charging storage is a typed source-integration endpoint for the built-in dock model, not an ordinary Rust resource handle.
A Chassis `charge_port` can select `storage="integrated"`, expose its local `socket.storage` requirement as `kind="charging_storage"`, and receive a public storage provider from a separate nested Electronics Battery through the containing System.
An actual Battery publishes `cell.storage`; immediate public aliases retain its canonical storage/output identity.
An integrated Component can omit `body` on Battery and Computing when the capability has no modeled mounting.
Any supplied `body` must name a Solid in that Component.
Explicit dock storage must resolve through a qualified Battery storage endpoint.

## Six-axis IMU

An integrated Component can declare `<imu id="inertial" body="housing" model="ideal" position="0 0 0" rotation="0 0 0 1" period_ns="10000000" freshness_ns="20000000" power_w="0.01"/>`.
The generated `physical::Bindings::default().imu_inertial.read(ctx)` returns `Measurement<ImuSample>`.
`angular_velocity` contains three typed `AngularVelocity` values in rad/s; `specific_force` contains three typed `Acceleration` values in m/s².
Both arrays use the current authored sensor frame, including its orientation relative to the Solid.
Specific force is a fixed-step boundary average of actual sensor-point acceleration minus gravity, including offset rotational motion.
Startup has no complete interval and returns Unavailable.
The existing physical allocation, logical sampling, freshness, depletion and authority-retirement rules apply to the complete sample.
The six-axis payload shares the existing bounded copied-message contract; a scalar payload or fabricated handle cannot masquerade as an IMU.
The six-axis contract supplies angular velocity and specific force.

An Encoder or IMU can contain a `measurement` element with `bias`, `noise`, `range` and `delay_ns`.
Encoder properties are scalars in metres or radians.
IMU fields contain gyroscope XYZ in rad/s followed by accelerometer XYZ in m/s².
Noise samples a deterministic uniform distribution within the specified half-width.
Range optionally limits absolute output after bias, noise and any Encoder quantization.
Delay is a whole number of physics steps and must be shorter than the freshness interval.
The published measurement keeps its original acquisition time and expires relative to that time.
Studio shows the delivery time when it differs from acquisition.
The effective Scenario or Scene seed governs each sensor stream.
Power loss discards measurements waiting for delivery.

## Indicator Light output

An integrated Component can declare `<light id="status" body="housing" model="indicator" position="0 0 0.06" rotation="0 0 0 1" color="0.1 1 0.2" power_w="0.02"/>`.
Generated `physical::Bindings::default().light_status.set(ctx, true)` requests On; `false` requests Off.
The captured resource kind gives these requests binary output semantics in the existing bounded physical-effect record.
The output has the current callback deadline and owning Driver/Host/Run authority; there is no public robot command or separate transport implied by a Light handle.
On activity is funded from actual canonical residual joules/output after fixed loads, Computing and Joint activity; Off has zero indicator activity demand.
Depletion, missing power, expiry, Host fault and Stop make current output Off while retaining the applied interval fraction and energy for inspection.
Restoring storage cannot revive an old request or retired Driver.
The authored frame and color position a visible indicator marker by default.
Set `peak_cd`, `half_intensity_deg` (1–40°) and `range_m` together to emit direct light along local +Z.
Optional `emitter_radius_m` sets the visible emissive area.
In a Scenario, use the generated `world::light(scope, id)` handle and call `Context::light_at(light, receiver, local_point_m, local_unit_normal)`.
A probe first returns a result at the next committed boundary.
The result includes current output, occlusion by physical colliders, and direct illuminance in lux.
Probe readings are privileged Scenario truth.

## Vacuum gripper

Attach a `vacuum` capability to the Solid that owns the cup, and position its mouth in that Solid's local frame with +Z pointing out of the cup.
The radius describes the contact region, `max_force_n` bounds modeled holding force, `engage_ns` sets the logical engagement delay, and `power_w` sets the modeled draw.

```xml
<vacuum id="cup" body="tool" position="0 0 0.0225" radius="0.025" max_force_n="30" engage_ns="20000000" power_w="4"/>
<simulation>
  <map_vacuum_command port="vacuum.set" target="cup"/>
  <map_vacuum_state port="vacuum.grip" target="cup"/>
</simulation>
```

Declare `VacuumServer` from `phoxal::capabilities::vacuum` on the Driver's shared ports.
Use `set_for` to send and refresh `SetVacuum { engaged: true }` as a continuous command.
Use `set_for` with `SetVacuum { engaged: false }` to release the cup.
Expiry and loss of simulation power also end engagement.
Observe the `grip` State for `Released`, `Engaging`, `Holding` or `Failed`.
The UR5e Vacuum System exposes the group through its Controller. [Library System](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/ur5e-vacuum/README.md)

## World lighting

Scenes may author `sun_lux`, `sun_azimuth_deg`, `sun_elevation_deg`, `sun_shadows`, `ambient_light`, `sky_brightness` and `exposure_ev` on their `environment` element.
`ambient_light` is in cd/m² and `exposure_ev` is the EV at ISO 100.
The sun is directional, with azimuth measured from +X toward +Y and elevation measured above the XY plane.
A Scenario inherits its Scene's lighting.
Studio previews the draft through **View → World lighting…** in the world owner.
Drag the shaded globe to adjust azimuth and elevation, or enter the exact angles in the adjacent fields.
Applying the draft makes one undoable edit.

## Logical simulation boundary

Try, Scene Free Play and manual Scenario Play use the playback worker.
Visual and headless scripted Scenario runs share one test session and call the same `Simulation::step` as the worker.
The visual runner's pacing, publication and inspection are presentation operations.

1. The test program observes the last committed physics state at time `t`, plus public responses delivered at the preceding boundary.
   Assertions use this observation's timestamp.
   Returning Continue stages validated stimuli and requests against the current captured tick and generation.
2. The step reads Joint coordinates and preceding contact and IMU truth at `t`.
   It runs modeled sampling, invalidation and expiry, dispatches eligible work to virtual Hosts, and executes due Driver callbacks.
   The Host uses the modeled sensors and their freshness rules.
3. The step allocates remaining power, applies the bounded actuator, passive brake, indicator and eligible physical inputs, integrates Rapier once, and commits the debit, authority and charging state for the interval.
   The worker can then publish an observation at `t + dt`.
4. The next scripted callback observes the committed state and any newly delivered responses.
   An exact trace digest covers Joint truth, sensor sample times, validity and values at each observed logical boundary.
   Public request outcomes and assertions are recorded separately in the report.

`Context::touching(a, b)` requests truth for those exact Solids, then checks their active collider pair at the next observed boundary.
The two endpoints must be observed together.
This supports pairwise test assertions even when either Solid contacts additional bodies.

## Scenario Controller clients

An async Scenario declares typed ports and connects them to its Scene System's public Controller.
Use `set_for` to refresh a continuous Command with a deadline in logical time, and `latest` to observe a fresh State publication.
Read later admissions through `context.responses()` and use Scenario truth for physical assertions.
The UR5e workcell checks a requested angular velocity and explicit release, and Egg Grip drives the arm and gripper through separate Controller ports. [UR5e workcell](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/ur5e-workcell/README.md) · [Egg Grip](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/egg-grip/README.md)

Requests are deferred by one logical step and admitted against the captured Controller, Host availability, callback budget and Computing energy.
The report records admission and any typed State or Event samples alongside privileged Scenario observations.

At most 32 public requests may be emitted per callback, within the existing 32 KiB frame.
A test may retain at most 4096 public requests/results; exceeding this evidence budget faults that Scenario only.
Reports retain ordered request/admission times, results and unresolved tickets, plus captured configuration, SDK and native executor revisions.
Finishing while requests remain outstanding reports Unfinished, rather than claiming that queued work completed.
Ending or cancelling a test retires its own world and authority; the free Scene Run remains independent.

## Scenario physical inputs

Generated `world::body(scope, id)`, `world::host(scope, id)` and `world::object(id)` handles retain the actual captured definition identity.
Body and Host handles target concrete physical declarations, and initial placement targets an independent System occurrence.
The native owner checks both identity and physical kind rather than trusting a handle or display name.
See the [physical Scenario example](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/scenario-interventions/README.md).

`context.apply_force(solid, point_m, force_n, duration_ns)` applies a load to a captured movable Solid.
Both vectors use the Solid's local axes, with a nonzero force up to 100 N and the application point within 1 m of the Solid origin and solver center of mass.
The force lasts for up to 200 ms in whole logical Steps and expires automatically.
`context.release_force(solid)` ends the active load sooner.
One timed force may be active at a time.

`context.initial_placement(object, position_m, rotation_xyzw)` sets an initial condition before the first Step, with a normalized XYZW quaternion and a position within 10 km of the world origin.
It rigidly transforms every body in the Free occurrence while retaining its local Joint/attachment frames and zero positions.
Fixed anchors require an authored placement.

`context.retire_host(host)` injects a one-way fault into the actual captured virtual Computing Host with an admitted Driver application.
Colocated Drivers retire together through the existing Host owner.
The remaining physical Scene continues; a new independent test session is deliberate recovery.
This provides no general Battery-state access, electrical wiring or authority over physical hardware.

Observations and assertions describe the current boundary before new inputs are admitted.
Physical inputs require Continue, are validated as one complete bounded batch and take effect before that physical Step; public calls retain their deferred admission policy.
Failed assertions admit no new inputs.
At most 16 physical inputs fit one callback, within the shared 32 KiB frame, and at most 4096 are retained per test.
Ambiguous duplicates, stale identities, invalid durations and unsupported physical targets fail explicitly.
Reports preserve ordered admission times and effects without modifying the authored source or the user's free Run.

### Runtime occurrences

Declare a passive Component as a Scenario spawn template with its own ID, relative source path, and definition UID.
The resolver requires the Component root to match the declared UID and validates that its entire resolved source is passive.
Place System participants in the Scene before starting a Run.

```xml
<spawn_template id="parcel" path="parcel/component.xml" uid="uid://naly7ynisncajidttvfvot6rqu"/>
```

Declare a field `parcel: SpawnTemplate` in the Rust test's `#[derive(phoxal::Resources)]` struct.
The field name must match the authored template ID.
Declare a named Frame in the linked Scene for a reusable world position and orientation.

```xml
<frame id="parcel_drop" label="Parcel drop" position="1 0 0.6" rotation="0 0 0 1"/>
```

Position uses meters and rotation uses a quaternion in XYZW order.
The `parcel_drop: Frame` resource field resolves that fixed pose when the Scenario is prepared.
Use a valid Rust field name as the ID for a Frame you intend to bind.
In Studio, use **Structure → Frames** in a Scene to add and edit Frames.
Scenario Setup shows the Frames from its linked Scene.
The async function takes the resource struct as its second argument and uses `ctx.spawn(&resources.parcel, resources.parcel_drop.pose()).await?` to create the occurrence.
The compiler reports a missing declaration at the corresponding Rust resource field.
The Scene owns its initial placements, which remain available through `world::object(id)`.
Templates can include Components with multiple Solids and Joints.
Each Solid needs a collider that supports dynamic bodies.
Preparation checks the definition identity and captures its geometry and collision shapes with the Run.
Simulated RGB and depth cameras use those captured surfaces for live copies, including their authored colors and imported appearance.
Spawned bodies participate in contact and rolling resistance using their captured physical model.

The returned `RuntimeOccurrence` identifies one occurrence within this Run.
`ctx.world(|world| world.pose(&occurrence))` reads its observed origin.
`ctx.clone_occurrence(&occurrence, pose).await?` copies the live articulation to a fresh independent occurrence at rest.
The new occurrence has independent physics state.
`ctx.set_pose(&occurrence, pose).await?` moves the entire occurrence and rotates its velocities with the new orientation.
`ctx.remove(&occurrence).await?` removes its physics bodies and Joints and invalidates the handle.
Scenario public port bindings still refer to the captured Scene.
Each awaited mutation resumes at a strictly later committed boundary.
Use `ctx.expect_within` to assert a condition on observed world state within a logical duration.
The condition can pass on any observed boundary up to and including the deadline.
Each new or reset Run starts with only the captured Scene placements.

Each callback can stage one mutation per occurrence.
A Scenario can declare up to 32 spawn templates.
Each Run can contain up to 32 runtime occurrences, with up to 64 bodies per occurrence and 256 runtime bodies in total.
Studio lists **Spawn templates** in **Structure** when setting up the test, and shows **Spawned bodies** there during execution.
The current Scenario report lists each intervention and its logical time.
The active Run displays runtime occurrences using their captured template geometry.
The [passive runtime occurrence example](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/scenario-basics/runtime-occurrences.scenario.xml) demonstrates the same operations used in a headless test.
