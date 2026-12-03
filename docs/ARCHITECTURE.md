# Studio architecture

Studio authors Component, System, Scene, and Scenario packages and runs them on a shared simulation implementation.
The Studio window and its CLI subcommands use the same source resolution, preparation, physics, and Scenario execution.
The [approved v1 architecture](PHOXAL_V1_ARCHITECTURE.md) defines the product and engineering target.
The [domain model](DOMAIN_MODEL.md) summarizes source and runtime ownership, and the [implementation plan](IMPLEMENTATION.md) records working paths, migration and qualification.
The multi-Host and active occurrence pilots below are historical evidence.
V1 uses one logical Host per executable System and independent pre-placed Systems in a Scene.
Build, release and physical testing follow the approved architecture, with specific packaging and admission decisions tracked in the implementation plan.

## Packages

| Owner | Responsibility |
| --- | --- |
| `phoxal-studio` | Single executable containing the native workbench, CLI subcommands, and Run and Scenario orchestration |
| [`phoxal-tooling`](../crates/tooling/README.md) | Local library for parsing, inert source resolution, resource and interface checks, and binding generation |
| [`phoxal-project`](../crates/project/Cargo.toml) | Document sessions, copy and reuse transactions, and journaled save and recovery |
| [`phoxal-geometry`](../crates/geometry/Cargo.toml) | Mechanical graph lowering, exact Sketch outline and cutout geometry, bounded asset decoding, surface queries, mass properties, and collision geometry |
| [Open Cascade worker](../crates/geometry/native/README.md) | Isolated STEP preparation and exact CAD inspection, supervised by `phoxal-geometry` |
| [`phoxal-runtime`](../crates/runtime/Cargo.toml) | Native Host and Scenario supervision and bounded request and reply validation |
| [`phoxal-host`](../crates/host/Cargo.toml) | Linux-local OS and runtime package inspection, device binding review, scoped GPIO ownership, and supervised serial input, status, and velocity grants |
| `phoxal` and `phoxal-macros` | Portable contracts and entry points for authored Behaviors, Controllers, Drivers, and Scenarios |
| Offline Library | Reusable Components, Behaviors, complete System Projects, Scenes, and supporting assets and material presets |
| Examples | Runnable jobs that demonstrate Studio and the SDK with local packages and explicit Library references |

The Studio Cargo workspace contains the application package under `studio/` and its library crates under `crates/`, relative to the workspace root.
Project and geometry build on tooling's authored source model.
Runtime consumes the portable SDK's Driver and Scenario contracts.
The desktop and CLI compose the internal crates through their Cargo dependencies.
The [package boundary test](../studio/tests/boundaries.rs) checks Cargo dependency direction and publication settings.

Studio opens the workbench when launched with no subcommand.
CLI subcommands finish without initializing the workbench.
The project and tooling suites exercise document ownership and transactions without the engine.
The workbench and entry point live in the [application source directory](../studio/src/).

Use repository-local crates to express production ownership as the implementation is subdivided.
Source preparation and execution are shared between native authoring and CLI commands.
Place test code according to the [testing guide](TESTING.md).

## From source to execution

1. Resolve and validate the authored source without running guest code.
2. Prepare the selected Driver or Scenario programs, generated bindings, and Cargo inputs in the build cache.
3. Capture the effective source and model, record its identity, and admit the required physics and Host resources.
4. Advance one logical world and publish observations and reports from the captured Run.

Program preparation is described in the [source and bindings guide](SOURCE_AND_BINDINGS.md).
The SDK revision and the executor revision identify different inputs.
Desktop presentation and authoring session state are outside executor identity.
Reports record the relevant captured configuration and results.

## Native Host applications

Studio builds one native application per Host and runs each managed simulation Host in a separate Linux VM.
An executable System admits one effective Host for its authored programs and Drivers.
The same Scene can capture several independent System occurrences and their separate Hosts.
The v1 build target uses automatically managed compatible Linux environments for both simulation and physical binaries.
Raspberry Pi 2 Model B Rev 1.1 and Jetson Orin Nano Super are the initial physical development targets.
Off-device builds started on both boards in the separate target-profile qualification at `261e8adf`. [Host qualification](IMPLEMENTATION.md#host-qualification-reported-on-2026-11-29)
The complete authored Project does not require a Cargo workspace.
The [build and artifact decisions](IMPLEMENTATION.md#build-and-artifact-decisions) record the agreed direction and remaining design details.
Physical hardware testing runs the current captured candidate on an admitted development target.
SDK and Driver packaging work proceeds independently of physical qualification.
The [target domain ownership](DOMAIN_MODEL.md) governs source migrations.

A Driver's `driver/Cargo.toml` is a workspace and its shared API package.
The `hardware/` and optional `simulation/` packages depend on that shared API.
Studio prepares applications in its build cache and selects the original authored packages as Cargo dependencies for workspace checks and Run preparation.
Studio fingerprints and stages the selected packages and their shared API, including workspace manifests needed for inherited dependencies.
The unselected Driver member stays outside the simulation source fingerprint and the Linux build snapshot.
The CLI implements the external compile checks through `check driver/Cargo.toml --driver-mode api|simulation|hardware`.
The simulation check selects the shared API when the workspace has no custom simulation package.
For Runs with custom simulation, the original simulation member exports a public `Simulation` type that implements the SDK Driver contract.
Studio supplies the captured resource table in its Host wrapper.
Component mappings can also supply the simulation provider using the shared API package.
The production provider model requires exactly one provider per public endpoint.
A Component can mix declarative mappings and custom simulation.
In the current pilot, its custom simulation provider receives only admitted virtual resources and runs alongside the captured world.
Open Code uses the authored workspace.
Qualify package selection with hardware-only dependencies unavailable and verify builds on a cold cache before migrating production Drivers.

The shared execution path uses the same fixed simulation step, Bevy and Rapier integration, and document transactions in Studio and the CLI.
Native isolation, logical-time scheduling, authority revocation, frame transport, and physical resources have independent qualification requirements.
The native process transport uses a bounded private control stream and one deadline for a complete request and reply.
Studio can retire the application process group after a stalled, malformed, or lost reply.
The process group handles lifecycle only.
Host resource permissions and effect admission belong to the Run and physical Host integration.
Play and authored Scenario tests use managed execution.
The logical virtual Host uses managed Linux, and exact Jetson Orin and Raspberry Pi 2B selections use their corresponding managed environments.
Reset reuses the captured sources and applications, and restarting uses the current sources.
Managed environment setup failures remain visible and the user chooses how to proceed.
The Run validates Driver reply identities and outcomes before admitting effects.
Studio stages one private captured executable per Host and models its Computing activity using the configured simulation budget.
The initial reply allows time for the OS loader and executable verification.
Subsequent replies use the callback deadline.
OS resource confinement and physical hardware testing remain separate qualification work.
The Light Strip Panel Scenario uses the authored API package and maps a typed switch Command to three powered emitters. [Light Strip Panel](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/light-strip/README.md#test-public-controller-ports)
A separate custom simulation regression checks authority revocation after a stalled callback.

### Managed Linux environments and transport

Studio owns physics, camera generation and Run logical time.
The VM backend owns provisioning and VM lifecycle behind a platform boundary.
The first production backend targets Apple Virtualization.framework.
Future Linux and Windows backends can reuse the shared supervisor, application protocol and typed communication graph.

Each executable System has one Host and uses in-process application ports.
Separate Systems in a Scene interact through shared physics and retain independent application state and authority.
The Run supervisor owns a private management session that remains responsive while application callbacks or consumers stall.
Camera samples use the Host's dedicated bulk stream with bounded memory and immutable pixel buffers.
The [implementation plan](IMPLEMENTATION.md#build-and-artifact-decisions) records the ARM64 builder and target-specific execution profiles.

Resolve APT requirements from `[package.metadata.phoxal.requirements.apt]` in the selected Cargo packages.
`builder` explicitly selects tools and libraries for the builder architecture, including tools invoked by a target package's `build.rs`.
`build` and `runtime` apply to the architecture on which Cargo compiles each selected package.
Build dependencies and procedural macros run in the builder, so both of their lists apply there.
When a dependency is compiled for both architectures, its lists apply to both.
On native ARM64 builds, the builder also receives the target's `build` requirements and the simulation runtime receives the target's `runtime` requirements.
Simulation excludes physical Driver packages and their hardware-only requirements.
Key provisioned images by the base image, toolchain and resolved requirements.
Recreate the affected image when its requirements change and reuse incremental builds for Rust source edits.
Keep images and build state under `.phoxal` outside Git.

The [VM qualification evidence](../qualification/linux-host/README.md) covers the external macOS and Ubuntu prototype.
Studio and the CLI use the integrated Linux backend for authored simulation and Scenario programs.
Studio compiles the captured Host application for its selected Linux target, stages it on a read-only virtual disk and owns a disposable guest disk per Host.
The macOS launcher supplies a private VirtIO control socket.
The existing Run supervisor checks reply identity and deadlines and revokes the failed Host's authority.
On Apple silicon, the shared installer verifies a pinned Ubuntu ARM64 image and prepares independent runtime and builder seeds and a signed launcher.
Virtual Linux and Jetson Orin share the ARM64 builder seed.
Raspberry Pi cross-compilation uses an offline clone of that seed with pinned cross-tools and the ARMv7 Rust standard library.
The Pi build uses a read-only Raspberry Pi OS sysroot.
Studio provisions required ARM64 builder packages on a derived copy with exact pins for the installed cross-toolchain packages.
The resulting package receipt and the verified Pi seed contribute to the compilation identity.
The managed Pi builder checks declared ARM32 build and simulation runtime packages against the package database in the pinned, read-only sysroot before running Cargo.
It accepts installed ARMHF and architecture-independent packages, checks exact versions when declared, and includes the admitted selectors in the build identity.
Provisioning extra ARM32 packages requires a target sysroot package source.
Physical runtime requirements continue through the Development Host requirements report.
Studio prepares the separate ARM32 execution environment to admit a runnable simulation capture.
The macOS app bundle includes the signed launcher and the Linux guest agents.
Setup checks the bundled tools against the installation recipe before use.
Studio expands the verified cloud image directly into a sparse raw disk.
Setup from a copied app bundle was qualified with only system tools in `PATH`.
Studio discovers the resulting installation in application state.
The installer publishes the installation after both bootstrap VMs shut down successfully.
The first Play, Scenario test, or CLI simulation build prepares the required environments inside the requested operation.
The Run and Scenario workers report setup stages and download progress through the same preparation state that reports source capture and compilation.
Cancellation shares the operation's worker token and prevents admission of a partial capture.
The authored Rust test program runs as a separate native application.
Each case starts the test program in its own virtual ARM64 Linux environment, independent of the subject System's target.
Each case uses a fresh Scenario process.
The test program communicates with captured applications through typed Controller ports and uses Scenario resources for physical observations and interventions.
Studio provisions declared runtime APT packages into a clone of that seed before launching the simulation.
The provisioning boot has a network interface and a read-only package request.
Simulation boots receive the captured executable and use the resulting package image offline.
Studio publishes an image only after the guest verifies its installed package versions and shuts down.
It includes the installed-package manifest in the captured Run identity and owns a disk snapshot for the life of that capture.
With a separate builder seed, Studio provisions build APT requirements there and executes Cargo in an offline ARM64 GNU/Linux guest.
A disposable networked guest fetches and vendors the locked Cargo dependencies with an empty Cargo home.
Cargo workspace discovery, dependency graph resolution, and lockfile generation run in that acquisition environment.
Studio stages Cargo manifests and empty files at the declared or inferred target paths for those operations.
The acquisition guest receives no Rust source contents or workstation Cargo configuration.
Studio retains the dependency disk after the acquisition guest unmounts it and reports success.
The offline builder receives that disk read-only and sees the captured local inputs at the authored manifest paths.
Local hardware packages can declare native inputs under `[package.metadata.phoxal.requirements.native-inputs]` with an HTTPS `url`, `sha256` and exact `bytes` count for each filename.
Studio validates bundled inputs or downloads the pinned bytes into its content-addressed cache, then stages them under the selected package's `native-inputs` directory in the offline builder.
The source seal includes the exact inputs at those package paths so an extracted release can use its bundled copies.
The builder uses its own Cargo cache disk, which Studio retains after a successful build.
Studio can reuse the last successful executable when the captured build inputs and builder image match exactly.
For warmed Linux captures, Studio also reuses the validated Driver descriptions for the same executable, source revision and runtime image.
It checks the cached descriptions against the current slot allocation and uses a fresh description guest when a record is missing or invalid.
Each Run still starts a fresh execution guest for each Host.
Studio transfers the selected executable to the independent simulation image and records the actual builder toolchain in the captured Run identity.
The simulation image receives its runtime APT requirements.
Commands, State and Events pass through the captured application's local ports.
Events and one-shot Commands use bounded queues with up to eight publications.
State, continuous Commands and Camera frames retain the latest publication and keep their original timestamps.
A Linux VM capture checks Rust port compatibility in the generated application built by its Linux builder.
The Run worker gives Stop a private Zenoh management session on a Unix socket with discovery disabled.
The supervisor can close native control and bulk sockets even when the simulation thread is waiting for a Host reply.
The Run retains process ownership and reaps its Hosts before publishing Stopped.
Free Play Reset prepares fresh Hosts against the existing capture and checks their startup replies at time zero.
The worker retains the current observation while preparing the replacement.
Successful Reset advances the Run generation, clears input authority from the old generation and preserves the playback mode for a healthy Run.
Stop during startup interrupts the replacement Hosts and retains the last admitted capture for inspection.
The camera Reset regression passed on native macOS and Ubuntu VMs using the existing capture after the authored Scene file was removed.
The VM worker observed 7.5 ms from Stop to the final Stopped readout while replacement Hosts were starting.
Native Studio review at 100% verified both paused and running Reset, and Stop during Reset at the 1280 × 800 minimum.
Independent periodic callbacks run in batches of up to four native Hosts, with one request in flight per Host.
Studio reserves Computing energy and admits replies in canonical occurrence order.
Callbacks that depend on revocable cooperative control retain ordered dispatch.
Physics advances at the completed logical boundary.
The three-Host qualification stopped during two overlapping callback stalls in 0.6 ms on native macOS and 2.8 ms on Ubuntu VMs, without recording a Host fault.
When the same callbacks exceeded their reply deadlines, both stalled Hosts lost authority at the same logical boundary and the healthy Host continued driving its lights.
Release signing and distribution remain qualification work.
Use the integrated light-strip, transport failure and camera workloads to qualify the managed runtime and its fault boundaries.

### Camera delivery to Linux guests

Hosts with an admitted camera allocation open a second private VirtIO socket for pixel data.
The allocation fixes each camera's resource identity, dimensions, format and intrinsics.
The Run sends the same bounded callback envelope used by the native Host, with timestamped references to samples on the camera stream.
A new capture sends one RGB8 or little-endian Depth16 buffer, and repeated reads of the same capture reuse the immutable frame already in the guest.
The two streams share the callback's wall deadline and the supervisor retires the Host if an incomplete or expired exchange cannot be admitted.
Simulation advances after the callback completes, so each Host has at most one camera-bearing callback in flight.
The integrated [camera Scene](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/perception/native-camera/README.md) exercises the complete path from Studio optics through the VM to the authored detector.

Typed Camera ports in the Host share immutable pixel buffers and preserve the capture timestamp and expiry.
Independent Systems in a Scene each receive samples for their own cameras.

### Native camera transport during migration

The native Host receives one read-only descriptor per captured camera at startup.
Each layout contains dimensions, pixel format and intrinsics for the lifetime of the Host.
The publisher owns three frame slots and sends a 33-byte reference on the existing control stream.
The reference identifies the buffer, slot, sequence and capture timestamp.
The SDK reads each new frame into a reusable buffer and rejects foreign, replaced or out-of-order references.
Driver samples retain the existing resource identity, capture time and freshness deadline.
Repeated callbacks can read the same fresh image, and camera values share immutable pixel storage.

One slot stays current and the supervisor pins a delivered slot until the Host replies or retires.
Consumers receive the newest available frame after their last successful callback.
Intermediate unread frames are superseded, and a capture is dropped if every reusable slot is pinned.
Gaps in the capture sequence expose the loss.
A 1,920 × 1,080 RGB8 stream uses about 23.7 MiB for the three slots and one reader buffer, excluding capture and model memory.
The standard Driver keeps an additional immutable image for its latest frame from each camera.

Run `cargo test --locked --manifest-path studio/Cargo.toml --package phoxal-runtime --test native_host` to exercise the asynchronous publisher and report capture-to-reply time, frame read time and a full-frame CPU detector time.
The fixture holds one callback while advancing the producer, then verifies the original frame and the newest frame pixel by pixel.
Across five runs on an arm64 Mac, the newest 1,920 × 1,080 frame took 4.0 to 5.0 ms from capture to reply, including 0.24 to 0.57 ms to read the buffer and 1.3 to 1.9 ms for the CPU detector.
The [native camera Scene](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/perception/native-camera/README.md) publishes authored RGB and depth images to a detector Behavior using typed Camera ports.
The local graph shares each immutable frame between readers and advances on logical boundaries.
Each route keeps the latest visible capture and the next staged capture.
The Host bounds queued camera pixels across all routes, discards expired frames, and drops a new frame when its admission would exceed the budget.
Scenarios use small typed detections or physical observations of the same Run.
Simulation admits up to 16 cameras and 8,294,400 total pixels per Host.
Studio's camera inspection samples a preview at the displayed size while the Driver receives the original pixels.
Physical Linux capture and model inference performance remain separate qualification work.

### Qualification gates

The v1 design uses named, typed ports with Command, State, and Event semantics.
Controllers own a System's public API.
Drivers use authored Cargo workspaces and may supply custom simulation.
Scenes own authored worlds, and Scenarios exercise independent Run captures.
Use the pilots to test the implementation of these decisions.

| Gate | Required evidence | Unlocks |
| --- | --- | --- |
| A. SDK contracts | Standalone Blinker and Controller examples, constructor and configuration checks, actionable invalid-declaration diagnostics, IDE navigation, and connection validation. State and Event fan out. Each Command input and output has one connection. Semantic confirmations expire when the relevant contracts change. | Production Behavior and Controller authoring |
| B. Driver packaging | Ordinary Cargo and IDE workflows use the authored workspace. A cold external simulation build uses the original package sources with hardware dependencies unavailable. One Light API drives three emitters, and each environment admits exactly one implementation per public endpoint. | Component and Driver migration |
| C. Execution | The shared Run drives multiple isolated Linux VMs with logical time. A stalled or crashed application loses effect authority, and physical resources are confined to their admitted owners. | Qualified managed runtime and physical resource admission |
| D. Perception | Full-resolution frames have capture timestamps and bounded buffer ownership. A slow consumer has a defined drop policy. Measure delivery and inference latency under load. | Camera-based workflows |
| E. Physical hardware testing | Measure motor feedback and camera delivery on Linux Hosts. Exercise shared RS485 ownership, disconnection, safe output, and recovery. | Qualified physical hardware testing |

The gates can progress independently.
Use failures to refine the implementation and reopen an agreed decision only if the evidence shows that it cannot satisfy its requirements.
Robot hardware and target Linux measurements belong to Gates D and E.
SDK, packaging, physical ownership, and Scenario work can proceed while those measurements are pending.

### Pilot evidence and cutover order

| Pilot | Evidence already available | Remaining qualification |
| --- | --- | --- |
| 0.1. SDK authoring | Blinker and Controller run from Cargo. Constructor, payload, port, and configuration tests exercise the portable SDK and macro expansion. | Use valid and invalid declarations in RustRover. Check navigation to authored types and whether diagnostics identify the field or constructor to fix. |
| 0.2. Typed ports | Studio checks port kind, direction, Command cardinality and wire contracts against the original Cargo packages. Independent types can connect with an explicit schema-checked revision pin. Links deliver messages on logical boundaries and reserve connected Component commands for the sole producer. The light-strip Scenario sends typed commands, reads the latest Controller State, and checks ordered delivery to two Event readers alongside physical assertions. | Refine live interaction through typed ports. Add interactive semantic confirmation. |
| 0.3. Driver packaging | The CLI selects original Cargo packages. Cold light-strip builds on macOS and in the Ubuntu VM use workspace-inherited dependencies and succeed with an unavailable hardware dependency and a hardware-only file larger than the build source budget. Simulation compile errors identify the authored file. Studio's Open Code opens the original workspace in RustRover, and standalone Cargo checks all three packages with a local SDK dependency. Physical topology selects the camera and Light Strip hardware members for a Linux AArch64 Cargo check launched from macOS. | Verify member diagnostics in RustRover and native linking with the target environment's hardware dependencies. |
| 0.4. Component simulation | Blinker and the Button-controlled indicator exercise mapped Light commands and sampled Button State. Differential Drive exercises motor deadlines and wheel Encoder State. The camera bench publishes RGB, depth, and Battery State. The motor bench combines mapped actuation and Encoder State with custom power diagnostics in one Driver. | Migrate existing Component drivers as their typed workflows qualify. |
| 0.5. Native Run | Free Play and Scenario captures drive native Host processes or Ubuntu VMs through the shared Run. Scenario reports record the transport and Host faults. The light tests exercise safe output and continued actuation after concurrent stalls. Free Play Reset uses a fresh generation and supports Stop during guest startup. Each Scenario seed starts fresh processes. | Qualify physical resource confinement and finish release-scale managed execution tests. |
| 0.6. Camera | Native callbacks receive full-resolution simulated frames. A transport fixture covers reader lag and records delivery, buffer read, and CPU inference times. | Measure sustained memory and delivery through a Linux camera path with target inference and representative load. |
| 0.7. Scenario | One Scene supplies the authored world. [Runtime occurrences](SOURCE_AND_BINDINGS.md#runtime-occurrences) use typed template and Scene Frame fields to await spawn, clone, reposition, removal, and logical-time assertions through the shared Run. Spawned geometry participates in camera sampling and physical contact with its captured appearance and materials. The earlier active-spawn pilot admitted resources and started independent instances of captured Host images. All shipped tests use async Scenario entry points. | Scenario public ports remain bound to captured Scene occurrences. An active Run retains the geometry captured at launch. |

Use Blinker, the shared Light API, and the three-emitter Component as the first end-to-end milestone.
Run the authored examples through Cargo, cold external preparation, the headless Run, and Studio.
Record the implementation, observed results, and open gates independently.

1. Qualify captured Behavior settings, structural port validation with semantic confirmation, async callbacks, and command lifetime and generation checks on the local runtime.
   Develop reads Behavior and executable Controller settings alongside port declarations during Validate.
   It uses the checked Rust types, units, documentation and defaults to present ordinary setting editors, with JSON available for advanced editing.
   Use Blinker and the Controller pilot to verify authoring, diagnostics, and observable delivery.
2. Qualify the per-endpoint Component simulation provider model with Differential Drive and Odometry.
   Exercise Light, Button, rotational actuator, Encoder, Battery and RGB/depth Camera through standard ports.
   Use direct Controller exports for Systems that expose existing ports.
   Migrate System-owned hardware into Components, preserving identities and updating references in schema 1.
   Integrated Components own Solids and movable Joints.
   Systems resolve their primary body through a Component and own only the rigid attachments between Component occurrences.
   DIY Wheel now owns its axle and Driver in a Component, applies typed torque through a custom provider, and publishes mapped Encoder State through a declarative Controller.
   DDSM115 owns its axle and Driver in a Component and uses one typed velocity Command and one encoder State for feedback.
   Robot V1 exercises the two DDSM115 motors independently through its Controller.
3. Retain passive Scenario interventions and record membership changes in the current result.
   Assert motion and contact history, physical button response, power interruption and fresh handles after Reset.
4. Resolve USB, RS485, Ethernet and GPIO connectivity and validate peripheral access from the System Host.
   Schema 1 Components declare typed interfaces, internal routes and Driver requirements.
   Systems wire Component interfaces through qualified occurrence paths while preserving connector identity.
   The bounded source resolver checks the topology, and `validate --physical` reports the unique reachable Host and its authored target environment.
   `check --physical` uses those assignments to type-check original hardware packages for each Host's Rust target.
   Robot V1 resolves both DDSM115 motors through one USB-to-RS485 adapter to its Jetson Host and checks their shared hardware package for AArch64 Linux.
   Use the resolved assignments for native environment provisioning, linkage and peripheral admission during physical hardware qualification.
5. Qualify managed Linux isolation, admitted authority, camera transport and native dependency provisioning for independent Systems.
   Exercise startup, Stop, Reset, failures and recovery through the same Run implementation.
6. Test the current candidate on authenticated development targets with explicit admission, start, stop, failure recovery and live observation.
   Preserve a verified candidate and its exact binaries when creating a named System release.
   [Named release and hardware architecture](PHOXAL_V1_ARCHITECTURE.md#12-physical-development-testing-and-phoxal-host) defines these separate workflows.

### Removal ledger

| Current path | Replacement and deletion condition |
| --- | --- |
| Generated composition-specific member and world bindings | Delete each generator when typed named ports or Scenario resource bindings cover its authoring and runtime consumers. |
| System-owned Drivers and inline physical definitions | Integrated Components own Solids, Joints, physical capabilities and Drivers. Systems own Behaviors and optional Controllers. |
| Nested Systems and per-program Host assignments | Reusable mechanics use composite Components. Each executable System selects one logical Host for all programs. Studio creates a temporary System to preview an executable Component. |
| Dynamic active System spawn and clone | Place independent executable Systems before launch and preserve passive runtime interventions. |
| Production Units and Fleet activation | Use authenticated development targets and physical testing of the current candidate. |
| Legacy mounting interfaces | Persistent rigid attachments use resolved Solid endpoints or authored named Mounts, including Mounts explicitly exposed through a composite. |
| Private nested Driver calls, generic Scenario calls and scalar operator controls | Typed Command, State and Event ports carry Scenario application messages through a captured System's Controller. Schema 1 validation rejects scalar aliases and Scene mappings. Physical Scenario resources bind to the captured world. Free simulation playback, inspection and Grab use independent Run operations. |
| Legacy SDK entry points | Delete the entry points, fixtures, and docs as the replacement contracts take over their supported workflows. |
| Scenario-authored environments | A Scene owns its reusable environment and independent participants. The Scenario owns the subject placement and trial settings and applies interventions to the captured Run. Shipped trial definitions place their subject directly and retain separate original Scenes for free Play. |
| Persistent execution recordings and Scenario history | Removed in favor of bounded live diagnostics, explicit camera snapshots, and current Scenario results. |

Reuse the existing Bevy and Rapier integration, physical capabilities and assets, document transactions, and shared interactive and headless simulation.
Keep the physical assertions and lifecycle regressions when their callers move.
Migrate authored XML directly within schema 1.

### Wider Studio roadmap

| Area | Dependency or qualification |
| --- | --- |
| Parametric geometry and CAD | Use the isolated Open Cascade worker with authored Solid feature history, local references, and independent derived geometry for rendering and physics. |
| Mechanical mounting and assembly | Keep rigid attachments in Systems or composite Components and movable Joints in integrated Components. Infer an unambiguous parent during placement and allow the user to select it in the Inspector. Qualify inference separately from the persistent relationship. |
| Project and Library | Anchor reusable definitions in Projects and resolve read-only dependencies against pinned Git Library snapshots. |
| External agent tools | Extend the self-documenting Studio CLI for shared engineering operations and qualify private local Project routing and document concurrency. |
| Git history and candidate changes | Refine repository workflow and review separately. |
| Physical hardware testing | Qualify target selection, installation, resource ownership and execution of the current candidate on Linux. |

Qualify persistent body-to-body attachments and direct schema 1 migration before enabling geometry inference.
The shipped Library, examples, and test fixtures now name their attachment bodies directly.
Their schema 1 source migration preserves physical body poses, joint and attachment frames, collision policies, and geometry acknowledgments.
The TT flywheel bench attaches its load to the rotating shaft, while the DDSM115 bench attaches the stator to the upright.
Run inference during intentional placement or alignment and save the selected parent with the attachment.
**Place & attach** stages viewport moves and rotations until the user accepts the placement.
On release, a translation handle can seat a unique nearby face contact along its allowed motion.
Seating is limited to 5 mm and one tenth of the smaller face's half-width.
Position & Rotation selects **Attach at this placement** by default for a single disconnected System group.
Studio saves the placement and a uniquely detected box face or cylinder end cap contact in one source transaction.
The body picker keeps the draft placement visible and lets the user select a parent that already has a path to the primary body.
Studio uses aligned contacting faces, a shaft seated in a compatible bore, and qualified STEP fastener fit as placement evidence.
Placement recognizes a cylindrical shaft engaged in an open bore retained by qualified compound GLB collision geometry.
It samples the inner wall around the shaft at several depths and tests the entire shaft for interference before inferring the attachment.
An inferred wheel attaches to the resolved shaft Solid, including inside an occurrence, and retains the motor's rotational Joint.
Qualify the workflow with a motor on a chassis, a wheel on a motor shaft, and a camera held by a bracket with matching screws.
Ask the user to choose a parent when placement leaves a gap or multiple plausible parents.
The [STEP fastener probe](../qualification/step-fastener/README.md) verified unique two-screw fit, manual handling of competing brackets, and a seated fastener in the repository RealSense model.
Production STEP authoring must derive fit data, render meshes, and physics inputs from the same imported source revision.
Studio can now place a Solid from an authored STEP reference through the optional native converter.
It retains the original bytes for revision checks and the derived display mesh for the active capture.
During deliberate placement, the worker checks the original STEP parts at their staged poses.
Studio saves a fastener-based attachment when two distinct seated fasteners identify a single body pair that agrees with any detected surface contact.
A single seated fastener, competing pairs, conflicting contact evidence, or unavailable STEP inspection opens the body picker.
Show the saved parent, how it was selected, and its connection to the primary body in the selected occurrence's Inspector.
Offer gap and interference overlays while preserving the saved attachment through geometry edits.
The **Attachment fit** overlay measures the signed separation of the qualified collision shapes at the two saved body endpoints.
It uses the current applied System geometry, keeps measurements within one micrometre out of the warning overlay, and reports unavailable pairs explicitly.
Imported Components remain read-only in the containing assembly, with **Open Source** or **Make Unique** for definition edits.
External Systems participate through Scene references.

## Repository ownership

The portable SDK is owned by [phoxal/phoxal](https://github.com/phoxal/phoxal).
The standalone workspace has `phoxal` at the root and `phoxal-macros` under `macros/`.
Both SDK packages share `1.0.0-alpha.1`, an exact prerelease dependency, and grouped Release-plz configuration.
Studio pins the SDK to one exact Git revision and will follow its own `1.0.0-alpha.N` sequence.
Studio and its CLI will ship as a precompiled application through GitHub Releases and `studio.phoxal.com`.
The V1 Alpha homepage and downloads are owned by `phoxal/studio-website`.
Keep `phoxal.com` as the organization homepage, with Studio as its primary product link and the product introduction on `studio.phoxal.com`.
Explain how Studio helps developers validate designs before fabrication, reuse Components and Behaviors, develop in Rust, run repeatable tests, and carry the same application contracts from simulation to hardware.
Use full Studio screenshots from existing examples in the latest release and list physical support at the level demonstrated by qualification.
Build the site in HTML and CSS with minimal JavaScript.
Use GitHub Actions for deployment and release metadata updates, with manual visual review on desktop and mobile.
`phoxal/examples` will hold complete downloadable Projects with pinned dependencies.
The v1 Library distribution plan uses a separate GitHub repository and complete tagged snapshots in the global read-only cache.
Resolve a Project's read-only dependencies against the recorded Git release or commit and scan definitions locally.
In development, Studio locates the SDK from its own locked Cargo dependencies.
The SDK fingerprint combines its own source with the fingerprint supplied by the resolved macros crate.
Checkout sources and the corresponding Cargo archives produce the same fingerprint even when Cargo installs them in separate directories.
The macOS bundle embeds the exact SDK workspace as an offline build input.
Studio reads material presets from the active Library catalog at runtime.
The macOS bundle fetches its Library from a declared Git tag and commit and includes that exact read-only snapshot.
Studio resolves the exact pin in Project-local portable sources, the installed cache, or its bundled snapshot.
Studio tests that use real Library or Examples sources take them at runtime from [explicit test inputs](TESTING.md#library-and-examples-test-inputs).
The standalone Examples use Project aliases for Library definitions and ordinary Cargo dependencies on the pinned Library packages.
Studio resolves both through the Project's exact snapshot, including when preparing Rust packages from an extracted release.

When extracting the repositories, give builds, bundles, tests, and examples explicit inputs with compatible revisions.
Verify each repository from a fresh checkout and reproduce the cross-repository workflows before considering the extraction complete.
Keep dependencies one-way and retain a single execution implementation.
Follow the [publication policy](../AGENTS.md#publication-policy) for the applicable distribution boundary.
