# Studio v1 implementation plan

This plan tracks implementation and qualification against the [approved v1 architecture](PHOXAL_V1_ARCHITECTURE.md) and completed workspace design.
Both refinements are complete.
Use native engineering workflows to identify implementation gaps and bring forward any product decisions that arise during qualification.
The [domain model](DOMAIN_MODEL.md) summarizes ownership, and the [Workbench guide](WORKBENCH.md) records the agreed design and current usage.
The [source guide](SOURCE_AND_BINDINGS.md) covers syntax supported during the change.

V1 covers the engineering loop from design and development through simulation, testing on physical hardware and feedback into design.
An engineer can create a named local System release from selected immutable artifacts and include their matching qualification evidence when available.
Migrate authored XML directly within schema 1, preserving intended behavior, UIDs, versions, connections, and asset ownership.
Move valid fixtures and examples along with readers, writers, editing operations, SDK and CLI.
Delete obsolete implementation paths once the workflows they still serve have moved.
Use the existing source transactions, resource admission, authority and shared Run preparation during migration.

## Current migration checkpoint

- Component terminology now appears in the source root, authored package paths, Studio and CLI.
- Projects now resolve at most one owned root System while keeping their initial editor entry independent.
  Source resolution refuses undeclared System files inside a Project and keeps another Project's declared System read-only when referenced from a Scene.
- Scenario runtime spawn and clone now use passive Component templates, and executable Systems are placed at capture.
- Mechanical composite Components can be authored in schema 1 and in Studio.
  Systems can address constituent Driver ports and hardware interfaces with qualified occurrence paths and capture independent Driver configurations.
  The [Twin articulated arms Project](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/twin-arm/README.md) resolves two independent shoulder Drivers against one virtual Host.
  Its [authored Scenario](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/twin-arm/scenario.xml) checks independent shoulder motion and fixed mounting geometry.
  The first result screenshot ran the outcome, freshness, count and runtime together and placed each timestamp directly after its assertion.
  The capture header now owns freshness, the results strip shows the outcome and check count, and assertion times align at the right of the expanded drawer.
  The drawer and object Inspector can stay open together.
  A second disposable Project started with an empty System and the same declared mechanical definitions and Hold torque package.
  One 12-operation grouped CLI edit placed both arms and the stand, attached both Behavior instances, authored their distinct settings and typed routes, attached both arms at their current poses, and selected the Host.
  The dry run predicted the saved revision, and all nine Solid poses and source identities matched the original.
  The copied Behavior kept its authored UID, version and Rust bytes.
  Native Studio rebuilt the same assembly from a disposable stand-only System.
  Both instances link to one local arm definition, sit at Y = ±0.12 m and Z = 0.035 m, and have distinct named attachments and shoulder connections.
  Both stand attachments reported contact without significant collision-shape overlap.
  The native test passed all seven checks, and CLI replay passed at seeds 7 and 11.
  The simulation reports still identify the four imported motor attachment endpoints as needing fit review.
  The Develop Browser lists Component Drivers by occurrence and edits System-owned overrides independently, including when two occurrences share the same Component.
  Settings for a simulation Driver use a bounded Describe call in managed Linux.
  Hardware-only settings come from a bounded compiler record for the authored physical target.
  A disposable twin-arm assembly ran one configurable Driver source with different torque settings on each arm and retained the left setting when the right override was cleared.
  Native Studio read the hardware-only sensor settings and saved a System override for one of two occurrences.
- The CLI can list declared Components, inspect the Project and validate its owned System using the shared resolver and mechanical graph.
- Scenes can place another Project's System from its local manifest, with the manifest and System source captured and read-only from the referring Scene.
  Independent Systems in one Scene can share a Component UID and version while resolving it from their separate exact Library snapshots.
- Studio has a persistent Project header with source history actions and live execution state, and Design, Develop and Test activities routed through the open session.
  The workbench and native tool windows share light and dark palettes driven by the operating system preference.
  The 24 px Status Bar shows the active length and angle units and keeps source diagnostics available through an overflow menu when space is limited.
  Maximize Work Area temporarily hides docked panels while retaining navigation, execution state, and the saved panel layout.
  The Design Command Bar identifies the mechanical edit scope and containing definitions beside the active definition and its actions.
  A native review entered System Assembly, opened a composite in Component Assembly and opened a parametric plate in Component Design.
  The plate rendered through the OCCT worker and showed its stock and bore in the CAD Timeline.
  A primitive spacer in the same assembly opened without a timeline.
  An offscreen **Done** interaction returned to the System while retaining the unsaved Component edit in the same Undo history.
  **Project definitions** in the Design breadcrumb opens declared local mechanical definitions in one Project session and retains the shared Undo stack, authored drafts, and captured Run state.
  Project saves and recovery use one stable owner across visited definitions, while each active root uses its own resolver package.
  Disposable checks covered an uninstantiated Component, edits and Undo across two roots, read-only linked access, multi-root recovery, and rejection after ownership was revoked.
  Project Settings edits the saved Project name and length display unit and shows declared Resources and exact Library Dependency availability.
  Length display can follow the application or use metres or millimetres in shared Studio controls, measurements and the Status Bar.
  Resources opens saved definitions and can add the sole root System while preserving the Project startup definition and other resources.
  Native macOS review verified unit changes survive reopening, the active resource is visible, and **Create and Open** saves the Component and switches to its Design workspace. [Project Settings review](DESIGN_REVIEW_EVIDENCE.md#project-settings-and-resources)
  Develop can create a named Behavior starter or attach an existing local Behavior package.
  Creating a Behavior saves its standalone Cargo package and System attachment together, and Undo removes the attachment while preserving the package files.
  Develop can create, edit or remove a System's typed port connections through undoable source edits.
  The mapped input picker omits inputs assigned to another connection and keeps the input on the connection being edited.
  An unchanged pair can show the last successful **Validate** result for the same authored source and Library snapshot.
  Validate reads public Driver, Behavior and executable Controller contracts from a bounded Rust compiler artifact and displays each port's occurrence path, direction, family and payload shape.
  It includes unwired ports, checks each simulation mapping and shows unmapped Driver ports as unavailable for connection.
  A repeated definition retains its own endpoints at every occurrence, including inside nested Components.
  Native review selected a composite in Design, opened its second Driver in Develop and returned through Design to the exact same Driver with Validate available.
  An offscreen check also preserved an unapplied occurrence rename across both switches.
  The connection picker lists available public inputs from that inventory.
  An offscreen workflow selected an unwired output and excluded a restricted group.
  A wiring-only edit leaves the declared ports visible while the captured software inputs remain current.
  The new pair still requires its own compiler review, and the whole-System result indicates that the wiring changed.
  Changes to Rust or other captured inputs invalidate the affected evidence.
  **Find Compatible Inputs** runs the nominal Rust message and protocol checks for the available candidates in the connection draft.
  Only candidates confirmed by the compiler are offered, and selecting one fills the input field for an explicit **Connect** or **Apply**.
  An offscreen workflow excluded a different Rust type with the same wire shape, a mismatched protocol, and an occupied input, then authored the selected connection in one Undo action.
  A native review dragged the button Driver's State output to the Indicator Behavior, reviewed the compiler's match in the Inspector, connected the pair and saved the System.
  Searching the table for `light.set` returned only its Command connection.
  Dragging to the occupied input showed its producer conflict and disabled Connect.
  Adding a second Indicator from the Project exposed both occurrence IDs in the Browser and selected the intended instance in the Inspector.
  Undo reversed the Behavior and connection edits individually, and Save restored the original System XML byte for byte.
  Develop also supports explicit semantic confirmation for independently authored Rust messages with matching compiled wire schemas.
  Native review of a `Command { on: bool }` pair confirmed the connection in the Graph and passed **Validate**.
  A change limited to Behavior source documentation made the confirmation stale, and renewed review kept the connection ID while changing its evidence.
  One Undo followed by Save restored the original confirmation byte for byte.
  The [saved Light panel review](DESIGN_REVIEW_EVIDENCE.md#confirming-independent-rust-payloads-in-a-saved-project) exercised the confirmed connection in Studio simulation and measured all three emitted outputs.
  Develop edits operating settings on each Behavior occurrence and executable Controller through undoable source edits.
  Values can come from a manual JSON value, a named CAD length, a primitive cylinder radius, or the distance between two Solid origins in the initial assembly.
  **Validate** and Run preparation check the references and require a public Rust `Displacement` field for a design-linked length.
  Develop's manual **Validate** action runs the shared typed contract compiler against applied System source and linked definitions.
  Verified port results are withheld when the Cargo-selected local Rust inputs change or cannot be verified.
  It supports cancellation and retains the last bounded diagnostics, indicating when a captured definition or Library reference has since changed.
  An offscreen Develop workflow ran the check and matched its result to the unchanged connection it validated.
  The broader cross-workspace journey, physical testing and native theme qualification remain open.
- Develop's **Build Simulation** compiles a standalone native application at a 2 ms step from applied System edits and resolved dependencies.
  The assigned Host determines the managed profile.
  Develop shows inline progress and **Cancel Build**, and the selected simulation status in the Status Bar opens **Build Output**.
  Compilation runs independently of Run.
  An installed managed environment supplies the target compiler and runtime.
  **Prepare and Build** prepares missing managed inputs before compiling.
- The recorded Jetson Orin build used Ubuntu 24.04 ARM64 and produced a 651,400-byte dynamically linked ARM64 ELF at a 2 ms step, with matching executable and lockfile checksums in the CLI receipt.
  Native Develop showed the build as **Current**.
  The managed Light Panel Scene completed 20 steps without Host faults.
- The recorded Raspberry Pi 2B Build Output showed a 652.8 KB ARM32 application at 2 ms, Host `emitters/controller`, Rust target `armv7-unknown-linux-gnueabihf`, and the Raspberry Pi OS Trixie profile.
  Editing a Rust input changed the Pi status to **Outdated**.
  The review restored the complete authored source checksums.
  With the managed Pi runtime installed, native Play reached **Running** with the ARM32 application at `strip/emitters/controller` and stopped on request.
  Scene Play offered the specific runtime setup with only the Pi builder present.
  It stayed stopped after cancellation and reached **Running** once the intact runtime was restored.
  Live CLI Start reported the missing Pi environment and left the Run unchanged.
- Play, headless Run and authored Scenario tests use managed Linux.
  Systems use their assigned Host profiles, and each authored Scenario case gets its own virtual ARM64 Linux process and environment.
  A preparation error is reported if the required environment is unavailable.
- The native Scenario qualification used the stock managed ARM64 Linux environment.
  Passive Scenario Basics and the powered Button Indicator each passed all three checks.
  The powered test exported its exact captured AArch64 ELF executables, Host and Scenario Cargo lockfiles and report.
  A named release packaged the sealed artifacts without recompiling.
  In a separate cancellation exercise, Ctrl-C retired the Scenario and subject launchers while the subject was stalled.
- `test --artifacts` exports the exact tested subject application, Scenario executable, both generated Cargo lockfiles, and byte-identical report for one Scenario whose selected cases all passed.
  The receipt identifies the captured System and Scenario revisions, Host, actual build profile and target, logical step, exact sizes and SHA-256 checksums.
  The report is evidence for the tested executable.
  A failed test can write its ordinary report without publishing executable artifacts.
  Separate export and report destinations protect tracked Rust source and avoid clobbering existing outputs.
- The Project menu's **Create Release…** saves a named ZIP from a saved Project and selected existing simulation artifacts.
  It freezes supported Project-owned definitions and exact pinned Library definitions, their model assets, and the authored Cargo source closure, including Driver code for both execution modes.
  The archive records the Library tag and commit and carries discovered license and notice files from the captured sources.
  The extracted Project resolves those pins from its own archive directory with an empty global Library cache.
  The ZIP carries the Studio-supplied SDK and its companion macro source for Projects that use the versioned fallback.
  Studio reads the extracted SDK for versioned dependencies and preserves the exact source identity when repackaging the release.
  The ZIP preserves linked Projects and standalone definitions in their relative folder layout.
  Its manifest identifies the primary Project entry and records each linked Project's saved manifest, UID and revision.
  It preserves the exact retained applications and both kinds of lockfiles where applicable, and writes sizes and SHA-256 checksums in `release.json`.
  The dialog lists the current passing capture from an explicit Scenario as a separate choice.
  It associates that exact tested subject application with the captured Scenario executable, program lockfile and passing report after verifying the saved Project, world and compiler inputs.
  Standalone and tested artifacts remain independent selections.
- The CLI creates the same kind of ZIP from managed artifacts sealed by `build --release-ready` or `test --release-ready`.
  The seal binds the captured Build or passing Scenario evidence to the saved Project and pinned Library source inventory using a portable checksum over paths, file content and executable permissions.
  Release admission checks Cargo's compiler dependency record against exact captured files, selected dependencies and generated build output.
  Managed Jetson and Pi builders carry that record through their offline build responses and preserve it for warm Build admission.
  Undeclared reads that a tool omits from Cargo's record remain outside that witness.
  The manifest retains `compile_only: true` for standalone Pi artifacts and attaches reports to their tested executables.
  The ZIP can include the exact retained Jetson Orin Nano or Raspberry Pi 2B hardware candidate.
  Its hardware manifest, application and lockfile stay usable as one candidate directory with the portable source seal beside them.
  The release manifest identifies the board, logical Host, Rust target, candidate hash and captured source revision.
  The CLI seals these builds with `build --physical --release-ready` and admits them through `release create --hardware`.
  The ZIP can record reference-only linked sources with exact restore paths, file hashes and permissions.
  Create Release includes a matching confirmed hardware test report when available.
  Native Studio and CLI verified this with an emulated GPIO Host.
- Rust input capture includes Cargo-declared library and build-script files outside the package directory and inherited workspace manifests.
  Managed Linux staging uses the same admitted file paths.
  A managed Jetson proof changed the source and executable digests after an edit to a declared sibling Rust file and preserved the lockfile digest.
  A change to unrelated sibling data preserved all three digests.
  Local Host and Scenario builds scope both Cargo output and intermediate directories by captured source bytes, lockfile, generated program and toolchain context.
  Studio retains up to eight recent compiled generations per local cache and reuses a generation after a successful post-build input check.
- Authored examples and Library packages now use Components for their former nested Systems, and Studio offers Component insertion inside assemblies.
  Seven passive catalog fixtures now resolve directly as Components, with their original Component identities, shapes, and placement data.
  The terrain and optical scenes matched their former observations, and Egg Grip passed the same three assertions after the source migration.
  The ToF sensors, GNSS board and antenna, and buck converter also resolve directly as Components with their original Component identities.
  A headless Scene using the moved ToF Components in Systems produced fresh range and depth readings.
  The powered Perception Bench remains a System so its modeled Battery can supply all five sensor readings.
  The rover selects its electronics Host by qualified path, and its single nested Battery automatically supplies the simulation loads.
  The ESP32 LED and TT flywheel benches use Behaviors to drive their Components through typed ports.
- Source resolution enforces Component-only assemblies and typed execution uses the Controller boundary for independent Systems placed in a Scene.
  Integrated Components own local Solids, Joints, exposed Joint coordinates and physical capabilities.
  Systems and composite Components attach included Components and resolve their primary Solid through a child.
  Joint edits preserve the placements authored by the containing assembly.
  If a new initial coordinate offsets an attachment on a moving Solid, the assembly must update the affected occurrence placement before Run admission.
  Virtual and physical admission use one explicit Host selection for each executable System.
  Separate System occurrences keep separate Hosts, and Studio edits each selection in Develop.
  Per-program Host fields and execution assignments in Systems are retired.
  Typed application ports use local delivery on the selected Host.
  Application events use typed ports, and existing Driver events remain available for live inspection.
  Studio Try places executable Components inside a disposable System and selects a compatible Host when exactly one is available.
  Try also supplies driverless modeled loads through a disposable System when the standalone Component lacks power.
  The VL53L1X produced fresh range data in Try, and the saved Scenario kept a read-only link to the same Component.
  The preview and a saved Scenario retain a link to the original Component package.
  Create Scenario also places an owned System when the subject is a Component.
  Standalone Driver authoring and checks require no Host, and Component source contains no local execution assignments.
  The Public interfaces editor exposes charging storage through resource requirements and providers.
  The legacy Child controls authoring UI has been removed.
  Battery and Computing may be bodyless integrated Component capabilities.
  Systems select a Host from included Components and automatically use the only Battery in their occurrence tree.
  The Controlled Rover uses a Behavior, typed Controller ports and Component wheel Drivers for its Scenarios.
  The rover and Native Camera Systems both use the same portable Battery Reserve Behavior through typed Battery State.
  Each System sets its own charge threshold and recovery point and decides how to use the Normal, Reserve, or Unavailable result.
  The rover retains its existing low-charge speed limit, and the camera Scenario observes fresh Normal State on its Controller alongside measured optical and Battery outputs.
  Native Camera also uses the portable Depth Obstacle Behavior to publish an estimate from fresh depth frames and identify unavailable readings separately.
  The four camera Scenario assertions passed with native Hosts, including a 1.939 m obstacle distance.
  Its wheel effort retains the original control gains and ends by the earlier command or Encoder deadline.
  The UR5e Workcell and Egg Grip use typed Controller ports for joint motion, target State and jaw control.
  The simulated arm retains its startup sweep and measured hold, and the electric gripper opens after command expiry or release.
  Source validation, typed edits and Studio Driver authoring enforce integrated Component ownership.
  Typed Command, State and Event connections replace private nested Driver calls.
  The Light Strip System exposes a typed `set` Command, and the Light Strip Panel Scenario checks typed actuation and feedback.
  Green LED and Worklight use continuous typed Light Commands that begin off and end by their deadline.
  The DC gearmotor accepts continuous typed shaft torque bounded by command and Encoder freshness.
  All shipped Library Components and examples now use typed ports for their application Commands.
  Scenarios communicate through typed Controller ports and retain their separate physical world handles.
  Shipped Systems expose Controller ports and contain no legacy Driver aliases.
  Studio has removed scalar command invocation and keyboard and gamepad mappings for Driver aliases.
  Free simulation uses independent playback, management Stop, inspection and physical Grab interactions.
  Schema 1 validation rejects legacy `<api>` aliases and `<input>` mappings.
  The SDK removes scalar Driver command macros, generated command clients and control lifecycle hooks.
  Driver configuration, read-only diagnostic queries and callback events remain available.
  The [Differential Drive example](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/differential-drive/README.md) runs the same Motion and Odometry packages against the original modeled wheel assemblies and DDSM115 hubs.
  The headless Scenario passed seven assertions with the same Rust trial.
  The DDSM115 hardware transport remains unqualified.
  The [Joint Position example](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/motor-encoder/README.md#joint-position) uses a reusable Behavior with a standard Encoder and velocity-controlled motor.
  Its Scenario checks positive and negative target settling, out-of-range rejection and command expiry with passive coasting.
  Typed live application control in Studio and physical target qualification remain open.
- Studio's Linux simulation preparation selects the managed Ubuntu 24.04 ARM64 CPU profile for the catalog Jetson Host.
  The profile selects the ARM64 GNU Rust target and participates in the build and capture identities.
  The CLI physical check admits the exact Raspberry Pi 2B Trixie target and verifies Rust's Linux ARM hard-float configuration.
  The Linux builder validates the declared architecture before accepting a build result or retrieving it from cache, and AArch64 staging uses the same ELF header check.
  Managed Cargo jobs carry their exact Rust target to the builder and include it in the build cache identity.
  Cross-linked AArch64 and ARM EABI5 hard-float samples validated against their own ABI requirements.
  The managed Raspberry Pi 2B profile accepts a saved System that selects `linux`, `armv7`, `raspbian-trixie`, and `armv7-unknown-linux-gnueabihf`.
  Isolated setup on Apple silicon used `setup-linux-vm --raspberry-pi-assets <kit>` with `--ubuntu-image` pointing to the pinned Ubuntu ARM64 image.
  The Pi builder derives from the shared Ubuntu ARM64 builder and uses 18 checksum-verified cross-toolchain packages, the pinned Rust 1.99.0 ARMv7 standard library and a read-only Raspberry Pi OS Trixie sysroot image.
  Develop's **Prepare and Build** action acquires these inputs automatically, installs the Pi toolchain offline and prepares the ARM32 runtime for the runnable capture.
  A cold setup in a packaged Studio app downloaded the official inputs and built the Light Panel, which showed **Current** for the exact ARMv7 target.
  `setup-linux-vm --raspberry-pi` downloads the same pinned inputs for compile-only work and accepts an explicit local kit through `--raspberry-pi-assets`.
  The installer verifies the official XZ archive, bounds and checks the decoded disk, and sends the resulting files through the same exact input checks as the local kit.
  Before Cargo runs, the builder verifies that the cross linker selects `Scrt1.o` from that sysroot.
  The normal `build --linux-vm-hosts` command produced a 652,844-byte ARM EABI5 hard-float ELF for the saved Light Panel at 2 ms, with interpreter `/lib/ld-linux-armhf.so.3`, a Cargo lockfile, and a matching `build.json` receipt with `compile_only: true`.
  A warm rebuild preserved the exact executable and lockfile bytes.
  A copied Light Panel linked against the sysroot's versioned libusb and produced a 652,896-byte ARM hard-float ELF with a `libusb-1.0.so.0` dependency and an import for `libusb_init`.
  Setup rejected a damaged package and Build rejected an absent installation.
  `setup-linux-vm --raspberry-pi-runtime` prepares both the builder and the separate Ubuntu VZ runtime and reports both installations in the setup receipt.
  The runtime uses checksum-pinned QEMU user mode 8.2.2 with an explicit Cortex-A7 CPU and mounts the same Trixie sysroot read-only.
  The runtime guest starts without a network interface and preserves the existing control and camera sockets.
  Managed Pi Run completed 20 Light Panel steps without Host faults, and the seed 7 Scenario passed all three assertions and exported its exact 652,844-byte ARM32 ELF with a matching receipt.
  The Native Camera Scene completed 17 steps without Host faults, delivered fresh 1920 × 1080 RGB8 and 64 × 40 Depth16 frames, and lit the detector indicator.
  Its seed 7 Scenario passed all four assertions, including an obstacle measurement of 1.939 m, and exported its exact 716,720-byte ARM32 ELF with a matching receipt.
  A fresh managed Jetson environment also completed 20 Light Panel steps without Host faults after the launcher change.
  Standalone managed simulation builds still produce `compile_only: true` receipts.
  The Pi profile provisions ARM64 builder requirements on a derived copy with exact toolchain package pins.
  The Light Panel built with an ARM64 native tool, reproduced its application and lockfile on a warm build, and completed 20 managed ARM32 simulation steps. [Pi native build tools evidence](DESIGN_REVIEW_EVIDENCE.md#native-build-tools-for-a-raspberry-pi-target)
  General provisioning of ARM32 build and simulation runtime packages and broader hardware qualification remain open.
  The CLI physical check reports one set of declared Linux runtime APT selectors per System, using one target-filtered Cargo graph for the selected hardware Drivers, executable Controller, and Behaviors.
  Build dependencies and procedural macros contribute their package requirements to the builder, and target dependencies contribute to the hardware runtime report.
  The Raspberry Pi fixture reported all three application roles, excluded build-only packages, and rejected conflicting versions across roles.
  Comparing them with packages installed on an authenticated Host remains open.
  The [managed hardware export](WORKBENCH.md#hardware-build) produces an inactive candidate with exact executable and lockfile digests, runtime package requirements and authored GPIO scopes.
  The GPIO LED bench exported for both Raspberry Pi ARMv7 and Jetson ARM64 and staged both filesets in an isolated Linux guest.
- Run playback displays **Current** or **Outdated** from the captured source comparison.
  In Test, **Build Output** shows preparation progress, retained failure diagnostics and the Host applications in the active free Simulation capture.
  The retained Scenario capture reports **Current** or **Outdated** separately from its test outcome, using authored definitions, geometry, Scenario Rust and Driver sources.
- Each independent simulated System reports estimated power for the last completed interval and cumulative consumed energy for the current Run generation.
  The existing Test Run inspector, CLI Run report and targeted live CLI observation expose these values for modeled and external simulated supplies.
  Accounting counts canonical consumers once and tracks charging transfers separately.
  Power estimates become available after the first valid completed interval.
  Native inspection and quantitative model qualification remain open.
- The Project and Library design defines the Welcome Screen, Robot, Component and Behavior templates, explicit Project saving and one contextual Library browser.
  Welcome and the Project menu share **New Project** and **Open Project** actions.
  The creation dialog writes a schema-1 Project with an initial definition from the selected template.
  Welcome uses a 224 px desktop sidebar, wrapped navigation at narrow widths and a scrollable list of 72 px recent rows.
  Project rows show the name, folder, startup definition kind and recorded last opened date, and open the current startup definition.
  Their contextual actions reveal the folder, organize tags, pin the Project or remove it from recents.
  The shared Library browser presents categories, results and details in independently scrolling panes, with a separate detail view in narrow windows.
  Native review at 1120 × 752 showed five complete Component rows, independently scrollable details, and the contextual action below the results.
  The offscreen native layout also keeps at least three results and the footer visible at 860 × 520.
  Catalog search includes declared capabilities, and details show definition versions, exact installed release provenance and authored software declarations.
  Global Library **Add to Project** stores a journaled dependency alias for an installed Component, System, Behavior or Scene.
  A Project records one Library snapshot by tag and full commit, and its aliases resolve stable definition UIDs inside that snapshot.
  Project Settings reviews a newer installed snapshot and applies it only after explicit confirmation.
  The CLI supports the same review and update with an exact tag and commit.
  The update validates the saved source closure and assembly relationships and changes the Project manifest through its save journal.
  **Add to Project** also imports an eligible bundled Component or Behavior as a journaled editable package with a fresh UID and source provenance.
  Repeated import reuses that Project copy, which the browser can open or serve to contextual placement.
  Design's **Use Component from Project…** stages saved local definitions and exact installed Component pins in the assembly viewport.
  The user can adjust the pose, review an optional named Mount alignment, and apply the occurrence and rigid attachment together as one Undo action.
  A definition outside the current editing package remains a linked Project resource.
  Native macOS review rotated a staged local Composite, connected it through an exposed Mount, and saved the occurrence and exact matching Mount frames.
  One Undo followed by Save restored the original System bytes and preserved the Project manifest.
  **Use Component from Library…** makes an installed Component available through an explicit **Add to Project** action followed by a separate **Place Component** action.
  Native review canceled placement and verified that the exact pin remained in `project.xml`, while the System draft and saved bytes and installed Component bytes matched the originals.
  The same pin then appeared in the Project picker, produced a saved linked occurrence, and remained after Undo restored the original System bytes.
  For a bundled Component, the same Design actions create or reuse an editable Project copy and stage that local definition.
  Native review added Rigid Egg to an empty Project, canceled placement, then placed and saved the copy through the Project picker.
  One Undo and Save restored the original System bytes and preserved the copy, its recorded provenance, and the original Library source.
  **Use existing Component…** stages a Component from the native file chooser in the same Design task, including read-only provenance for an external definition.
  Native review canceled a linked preview, then saved an exact UID reference and named rigid attachment together.
  One Undo followed by Save restored the original System bytes, and both external Component files retained their original bytes.
  Scene insertion continues to review and add a free occurrence.
  **Behavior → From Library…** in Develop ensures the exact installed pin or reuses an editable bundled copy and adds an undoable System Behavior occurrence.
  The Library retains read-only browsing of original definitions.
  Broader native Welcome and Library qualification remains open.
- The System menu and `system bom` derive integrated Component quantities and stable identity from the current or saved System source.
  They expand composite Components and show a modeled material where the Component declares one consistently.
  Optional Component procurement records supply purchased or manufactured classification and available product or material details.
  Components without procurement metadata report unspecified.
- Scenario Setup links a reusable Library Scene by dependency ID and exact UID and preserves the Scene's cached source.
  A declared Scenario can place its Project System in an environment-only Scene.
  Switching Scenes preserves the subject's occurrence identity and applicable initial placement.
  **Create Scenario** from a saved Project System and `project create-scenario` save the Scenario, its companion Scene and the Project registration together.
  Schema 1 uses one owned System Include with its exact UID as the Scenario subject.
  The 21 authored Scenarios place their subject directly and preserve the original free Play Scenes.
  The resolver admits independent Scene occurrences of the same System with distinct IDs, while binding trial overrides to Scene participants.
  Creating a Scenario directly from a standalone System or saving a simulation preview creates an owned test package with a separate environment.
  All 21 migrated Scenarios resolved and the 29 original example Scenes retained their bytes.
  Six headless trials covering Scenario Basics, Traction, Egg Grip, Rover Interventions and Native Camera passed all 22 assertions, with their receipts matching the exact Scenario, environment and subject System.
  Free Play advanced the original Scenario Basics Scene by 20 steps, and 547 checked source files retained their hashes across the trials.
  In native Studio the button Scenario opened its owned System and returned to the same trial, then passed all three assertions at seed 1 in 204 ms of simulated time.
  **Related Scenarios** on an owned System lists declared Project Scenarios whose resolved subject is that System.
  An offscreen menu check confirmed that this includes nonstandard Scenario filenames and excludes a foreign System with the same UID.
- The Test transport exposes captured Reset and a **Fast** mode that advances the existing fixed-step simulation at the achieved workload speed.
  In one native passive Scene review, Fast displayed 892.88× and Realtime displayed 1.00×.
  Pausing and resetting returned the transport to `00:00.000`, where the engineer could select Realtime again.
  Six focused checks passed, including fixed-step equivalence in headless execution.
- **Create Project from System** in the Library and `project create-from-system` copy the published System's owned closure under fresh local identities.
  Shared owned definitions stay shared inside the new Project, and external definitions resolve from its one exact snapshot.
  The review lists the saved Scenarios that will travel with their locally owned Scenes and Rust programs.
  Robot V1 declares its System, chassis, the two drive Scenarios, their Scenes, and one passive barrier Component in its published Project.
  When an owned Rust program depends on external crates in the pinned Library, the copy stores that exact snapshot with the Project so generated bindings and authored programs share the same Cargo package identities after a move.
  The relocated Robot V1 passed both Scenarios in managed ARM64 Linux with the installed Library cache unavailable.
  CLI release export retained both managed Linux receipts for the same target, and both Scenarios passed again on macOS from the extracted ZIP with the original Project moved and the Library cache unavailable.
  Project Settings keeps a Project-local bundle pinned so a manifest-only update cannot split the XML definitions and Rust dependencies across Library snapshots.
- **Create Component** under **Project Settings → Resources** saves a standalone Component and registers it in the same Project transaction.
  Studio opens it in Design while retaining existing edits and Undo history across Project roots.
  A disposable Project exercised creation with and without a System, then placed two occurrences of the new definition independently.
- **Create Editable Copy** registers a self-contained integrated Component from the exact installed Library snapshot with a new local UID and source provenance.
  The copy opens in Design within the same Project session and leaves the Library snapshot and aliases intact.
  An offscreen Library workflow copied an installed gearmotor, opened the editable definition, and retained the System's unsaved edits and Undo history.
  For a composite, the action registers an editable outer definition and reuses exact Library members, retaining the occurrence IDs, placements, and attachments.
  Existing aliases are reused, and missing member aliases are saved together with the local definition.
  A disposable copy preserved distinct placements of a shared member and rejected a package whose member would lose an asset when linked independently.

## Requirement audit and next acceptance slices

### Native interface review, 30 November

The latest Design Workflow Review reviewed the Twin Arms test capture on `main` at `c3bb1259`.
The Develop GPIO export landed first.

- In the supplied Twin Arms screenshot the primary System is already selected, every arm segment has a turquoise box, and the stand changes color.
  A new capture now opens unselected.
  Selecting an occurrence tints its visible geometry in the engineering viewport.
  Clicking empty space restores the authored appearance, and the orientation indicator stays available.
- The same screenshot shows three bordered Activity buttons, similar fills across chrome and panels, and a results pane that takes about half the work area.
  A continuous Activity rail, differentiated neutral surfaces and compact controls now frame the viewport.
  Passing results collapse to a summary and failed results open the assertion drawer.
  The drawer can be dragged, maximized and restored independently of the Inspector.
- An intermediate screenshot showed the same report action in the transport and drawer.
  The visible drawer now owns access to its report.
  Its expanded view starts at the assertion measurements, with setup warnings one click away.
  A compact playback check also exposed a wrapped Pause status when the Inspector was widened.
  Playback now groups the lifecycle controls and their timing together.
- Collapsing Results with the Inspector open previously recentered a selected Solid near the viewport edge.
  The offscreen Scenario reproduced the camera pivot moving by about 253 mm as the viewport grew vertically.
  Camera correction now requires a loss of viewport width, preserving the adjustment when the Inspector narrows the model view.
  In native Twin Arms, collapsing Results returned 150 logical points to the orthographic viewport and kept the left arm selected, with the same four Solids in the Inspector and seven passing checks.
  Reopening Results restored the same framing at its previous height.
- The first light screenshot of an authored blue Solid showed too little separation between its selected and unselected colors.
  The engineering view now chooses a lighter or deeper blue when its normal selection tint is too close to the authored material.
  Selection and hover preserve the source material, emission and independent camera image.
- In the native GPIO System baseline the physical wiring table and target are legible, but the required Driver output and its reachable Host interface are absent.
  Add the scoped requirement and an export action where the developer reviews wiring.
  The native Save panel suggested `gpio-requirements.json`; cancelling returned to Hardware and saving produced byte-identical output to the CLI.
  A separate Scene screenshot showed a missing breadboard in the temporary fixture.
  Restoring its sibling dependency produced a valid System before reviewing the Hardware page.

The native macOS Test layout review used a retained seven-check Twin Arms fixture result.
The four setup warnings refer to outstanding attachment reviews.
They remain individually accessible alongside the passing result.
The working area was checked at 1440 × 900, 1280 × 800 and 1024 × 640 logical points.
The screenshots include the additional native title bar.

| Native capture | Light | Dark |
| --- | --- | --- |
| Immediately after a passing run | [Unselected model](images/twin-arms/light-normal.jpg) | [Unselected model](images/twin-arms/dark-normal.jpg) |
| Left arm selected | [Component and Inspector](images/twin-arms/light-selected.jpg) | [Inspector beside expanded assertions](images/twin-arms/dark-selected.jpg) |
| Collision shapes enabled explicitly | [Diagnostic outlines](images/twin-arms/light-collision.jpg) | [Diagnostic outlines at 1280 × 800](images/twin-arms/dark-collision.jpg) |

The [compact 1024 × 640 capture](images/twin-arms/compact.jpg) shows the viewport and expanded results at the supported minimum.
Reversing the right motor torque in a disposable copy exposed a failure that initially opened on three passing assertions.
On rerun the [failure drawer](images/twin-arms/failed.jpg) opened directly on the right shaft and its measured +20.943 rad/s, with one of seven checks marked failed.
The exported report retains the original order of observations.

### Project navigation across Design, Develop and Test

On the previous build, selecting Design during a Twin Arms capture produced an instruction to return to Test.
Starting from its System, Test offered Try and Create Scenario while omitting the Scenario already declared in the Project.
The Activity rail now selects a Project workspace independently of the source file type.
Opening an authored target keeps the same document session, write lease, dirty sources and Undo history.
Switching out of Test keeps its execution and restores the authored camera.
Returning to the same Scenario restores the capture camera, selected occurrence, Inspector and report.

- The intermediate far-right **Test Target** menu showed two Scene rows, clipped the longer name and hid the Scenario below the scroll area.
  Open the Project's Test targets from the current Scene or Scenario title beside **Simulation**.
  The native Twin Arms menu shows the two Scenes and the Scenario in full, with the current Scene marked and the ordinary definition actions below. [Project test targets](images/twin-arms/project-targets.jpg)
- On first entering Test from a System, the target names initially looked like ordinary body text.
  The landing now uses a bounded list with a whole-row button for each target, a type icon, its name and a navigation arrow.
  In native Light mode, selecting the Scenario opened its test setup and selecting the bench Scene opened its stopped simulation. [Test landing](images/twin-arms/test-landing.jpg)
- A Scene-only Project exposed its Scene title and source toolbar in the empty Design and Develop views.
  Both workspaces now show an activity-specific empty state with **Open Project Resources…**.
  Project Resources offers local System or Component creation and retains the current Project. [Empty Design workspace](images/twin-arms/resources-empty.jpg)
- Native Studio opened the Twin Arms startup Scene and then **Twin arms move independently** in the same Project.
  With the left arm selected, Design opened the editable System.
  Changing its name and choosing Develop showed the applied name and unsaved state in the Software workspace.
  Returning to Test showed **Outdated**, the original seven passing checks and the left arm's four Solids.
  Undo in Design restored **Current** on that capture. [Retained Scenario on returning to Test](images/twin-arms/workspace-return.jpg)
- The earlier **Run updated test** command used the older saved source after an applied edit in Design.
  **Save and run updated test** now saves applied edits through the Project journal and checks the write lease before starting a replacement with the captured seeds.
  An unresolved external file change prevents the replacement from starting and keeps the current capture, report and applied draft available.
  Offscreen qualification reproduced the older-source run, verified refusal on a disk conflict, then verified the new capture against the exact saved edit after resolving the conflict.
  In native Studio the same action wrote the renamed Twin Arms System to disk, cleared **Unsaved changes**, and refreshed the visible capture status to **Current**.

### Placing and wiring repeated Components

The second insertion initially required manually closing the first occurrence's untouched Properties panel.
The Project picker and named attachment commands can now close a clean inspection, and pending edits still require an explicit Apply or Cancel.
The first placement screenshot showed translation and rotation handles covering much of the translucent candidate.
The placement panel now separates **Move** and **Rotate**, names the definition and occurrence, and uses a higher-contrast preview.
At 1024 × 640 the panel originally clipped its fields and the bench ran off-screen.
The orientation control now leaves the placement fields accessible, and camera framing keeps geometry inside the unoccupied part of the viewport.
Long names in Structure wrap to keep the occurrence suffix visible.
Native drag checks changed only the intended translation or rotation axis, and Cancel discarded the extra draft.
The Develop Browser and connection pickers originally showed generated IDs for the repeated shoulders.
They now show the named occurrence paths, and the connection table uses the same labels while retaining stable addresses in the source.

### Target-specific Develop Build Output

In the Button Indicator review, an authored Rust error left the selected-target indicator at **Outdated** while the Build menu reported the failed attempt.
The Status Bar now reports the selected target's latest attempt, and Build Output reports the previous successful artifact's freshness independently.
In Develop, the selected target opens Build Output from **Not built**, before an artifact exists.
Both Build Output and the Develop **Build** menu operate on the same selected target.

- Native workbench review reproduced an over-tall idle window and a compact success view that clipped the executable size.
  The idle window now starts at 240 logical points and refits when success or failure adds details.
  The layout keeps the artifact fields and **Close** visible together.
- The native interaction review exercised opening Build Output from **Not built**, closing it during compilation, switching activities and cancelling the retained attempt.
  On a compiler error, Build Output identifies the authored source and keeps any previous successful artifact in a separate section.
  **Open Code…** opens the identified package through the configured editor.
- Offscreen qualification verified that a running Raspberry Pi build remains reachable for cancellation after removing its authored Host.

### Test Bottom Panel and Inspector

In the native dark-theme review, selecting the left arm in the retained Twin Arms capture opened **Run data**.
Opening Console then hid Run data and added a second bottom panel.
Expanding the charts moved Run data below the viewport and collapsed the test report.

Test now uses one 30-point tab strip for **Test results**, **Charts**, **Logs** and **Problems**, with the existing Inspector available independently.
In the native repeat, opening Charts, then Console and Problems, and returning to Test results kept the left arm selected, its Run data visible and the same seven-check result.
With no pinned observations, Charts shows the selected object's captured signals.
The Status Bar attachment-review count opened Problems directly and listed four current attachment diagnostics. [Problems](images/test-workspace/problems.jpg)
Logs retains application messages and filters, and the Console window dock action returns to the same Logs tab.
Setup warnings belong to the test result, and scoped Driver logs and execution events remain available in the Inspector.

The first integrated screenshots showed a clipped time axis at the 180-point default height, a single vertical scale label on the first refit, and a clipped passing verdict at 1024 × 640.
The first chart now fits the default height with 0 and 20 rad/s marked on the vertical axis and both time endpoints visible. [Charts](images/test-workspace/charts.jpg)
Native Dark mode review at 1440 × 900, 1280 × 800 and 1024 × 640 kept the report and Inspector reachable.
At minimum width, **Passed · 7/7**, the four tabs and the three report controls fit in one row. [Compact test results](images/test-workspace/results-compact.jpg)
In Light mode, reversing the right motor in a disposable Twin Arms copy opened Results on the failed right-shaft assertion while leaving the selected arm's Inspector available. [Failed test](images/test-workspace/failure.jpg)
Five offscreen Console checks passed, including a cleared log with a current Problem and a resolved Problem whose unrelated runtime warning remained in Logs.

### Captured telemetry plots

**Add to Plot…** in the Signals Inspector offers the selected object's recorded scalar series with their capture units. [Captured observations](images/telemetry/add-to-plot.jpg)
The Charts tab keeps one plotted series per pin and identifies it by the exact occurrence and recorded signal.
Each card displays the current value or availability, its sample time, and its simulated provenance.
Free Runs and Scenario captures keep separate in-memory pins by Run and captured configuration.
A Reset retains those pins and reads only the new generation's bounded samples.

Pinning requested torque for both identical shoulder joints produced independent +0.025 and −0.015 N·m readings.
Changing the Inspector selection kept both pins, and removing the left pin left the right pin intact.
The first screenshots exposed a clipped chart from an oversized heading and a second chart below the visible fold.
The renderer now bounds the headings and lays out the two cards side by side at the default workbench width. [Twin Arms requested torque plots](images/telemetry/shaft-plots.jpg)
Both plots show their full time axes and visible left and right occurrence prefixes at that width.
Long labels and paths have full hover text, and narrow drawers stack the cards.
The first Light theme review exposed Joint readings in the Encoder picker because both share one address.
The picker now filters by capability and offers just position and velocity for the Encoder. [Encoder picker](images/telemetry/encoder-picker.jpg)
Reset kept the Encoder velocity pin at time zero and displayed **No sample** with an empty chart. [Encoder after Reset](images/telemetry/encoder-reset.jpg)
After stepping to 0.008 s, the same pin showed a fresh 0.000 rad/s reading with sample time 0.000 s. [Fresh Encoder reading](images/telemetry/encoder-zero.jpg)

### Search Project and Find Action

The Chapter 07 search slice uses the Application Header menu and distinct keyboard shortcuts for authored navigation and application commands.
**Search Project** matches names and paths locally and resolves the selected result to its exact current authored entity.
**Find Action** searches a separate command catalog and invokes the same validated action as the normal controls.
Physical preparation and activation retain their explicit controls.
The first Twin Arms review returned only attachments for **Dual output shaft** because the placed Solid comes from a linked Library definition.
The index now includes the two placed Solids, leads with their distinct occurrence paths and labels the linked source read-only.
The first palette screenshot also exposed tight query padding and a missing Return glyph.
The query is now vertically centered with more padding, and the footer names the Return key in text.
The read-only Design Inspector omits editing instructions for linked imported geometry.
Native review also exposed shortcut events arriving after Command was released and inserting a stray character while switching modes.
Studio now preserves the modifier state at each search key event and suppresses its paired character.
In the default Dark workbench the search highlighted distinct paths for both linked shafts, and Down and Return opened the right shaft in Design. Twin Arms search results
At 1280 logical points the Light Inspector retained the Right arm breadcrumb and the selected read-only Solid with its edit instructions removed. Exact linked selection
Command-P opened Search Project and Command-Shift-P switched to Find Action with an empty query.
At 1025 logical points searching for hardware activation showed the empty state with the available Close hint. Compact empty state
Searching for Develop showed its shortcut, and Return opened Develop Software. Compact Find Action
Nine focused checks passed, covering both search modes, stable occurrence routing, changed-source rejection, keyboard modifiers and the existing navigation and Undo paths.

### Current Problems and authored navigation

The first Twin Arms review showed four paragraphs of attachment warnings in Test without an action, while Design opened retained Logs for the same status count.
The Status Bar now opens the shared current **Problems** view in Design, Develop and Test.
Docked and detached Console offer the same Problems and Logs tabs.
The current list derives directly from the resolver and model owners.
Clearing Logs leaves active diagnostics available in Problems.
Attachment rows summarize the condition, show the full occurrence context and offer the native review action.
The detail control expands the original endpoint evidence, including whether the saved attachment remains active.
Resolver diagnostics retain the authored source location and open the exact object or its owning definition.
The first native implementation left blank space above the first row and omitted the active arm from the attachment editor breadcrumb.
The revised drawer bounds row height, and Design labels the active occurrence beside the assembly context.
At the default and compact macOS widths, the Test drawer shows three complete rows before scrolling and keeps the fourth action reachable. Compact Test Problems
At 1280 logical points the **Review attachment…** action for `rig/right_arm/link_mount` opened `link_mount` in Design with **Right arm** visible. Exact attachment review
The detailed warning still identified the unreviewed endpoint and said the saved attachment remained active.
Applying and saving the shared review reduced the current warnings from four to two.
Returning to Test retained the original seven-check fixture result and labelled the capture **Outdated**. Retained capture after repair
In Dark mode, an invalid Mount displayed its resolver message and `component.xml:4:34` in the docked and detached Problems views.
After redocking, **Open owning definition…** opened the Component's Definition window. Source diagnostic
Fourteen focused tests passed, including row sizing, exact attachment and source navigation, stale rejection, Console history and workspace restoration.
Build failures remain in Build Output, which retains the compiler messages and attributed file spans.

### Compact Structure sidebar

The first Twin Arms Design screenshots showed ordinary Component rows taking a second line for source metadata and no independent sidebar collapse control.
Authored and captured Structure now share a 32-point title and 16-point tree indentation.
Ordinary 26-point rows show metadata inline when it fits and expose the full description on hover and through accessibility.
Relationships retain their explicit endpoint subtitles in both the regular and filtered views. Design with Structure expanded
The 248-point default can be resized between 200 and 480 points where the window has room.
Narrow windows temporarily cap the rendered width and keep the preferred width for wider windows.
At compact width, hiding Structure kept the selected Right arm Inspector and Problems visible.
Maximize Work Area and Restore preserved the independently hidden state. Compact Design with Structure hidden
The first compact reopen left the selected row below the fold, and widening Structure could replace the viewport with Properties.
The revised layout scrolls the selected row into view on reopen and limits temporary width while the docked Inspector and viewport can fit together. Compact Design after reopening
An authored viewport selection reopens a collapsed Components group to reveal the selected occurrence.
In Dark mode at 1280 logical points, hiding and reopening the captured tree retained the exact right shaft, its Run data and the original seven passing checks at 0.154 seconds. Restored Test Structure
Twenty-nine focused checks passed, including resize and reopen behavior, relationship rows, authored and captured selection, and the shared Console and layout preferences.

The [architectural milestones](PHOXAL_V1_ARCHITECTURE.md#15-acceptance-gates-and-milestone-ordering) define product acceptance.
The approved audit inspected remote commit `261e8adf` and earlier recorded checks.
The worktree has advanced since that baseline.
Follow the [execution order](#execution-order) from the completed refinement.
Retain the existing document transactions, bounded resolution, CAD worker, physics, typed SDK contracts, Library snapshot cache and CLI entry points.
The local [source parser](../crates/tooling/src/source/parse.rs), [Project resolver](../crates/tooling/src/project.rs) and [Scenario resolver](../crates/tooling/src/resolution.rs) now enforce Component-only geometry and Driver ownership, one owned System and one Library snapshot per Project, one logical Host for executable Systems, and a Scenario-owned subject.
The shared `Assembly` representation still warrants a review of what Rust callers can construct outside these validated boundaries.
The checkpoint above records existing evidence and the slices below identify gaps in those workflows.
Prefer complete, inspectable Design, Develop and simulation workflows on an ordinary Project and progress the first hardware LED milestone in parallel once the relevant admission gates are in place.
Use the [approved Test workspace](WORKBENCH.md#accepted-test-workspace) to qualify the interactive and automated paths, captured Run lifecycle, observation provenance and separate physical controls.

- **Native engineering workspace (partial).** The [workbench](../studio/src/workbench.rs), [Develop workspace](../studio/src/workbench/develop.rs) and [Scenario results](../studio/src/scenario_ui/results.rs) own presentation over one Project and Run session.
  A [fresh Button Indicator Project](#next-vertical-acceptance) now covers the ordinary Design and Develop path through Build and live CLI interaction.
  The native simulation preview and **Save as Scenario** also kept the original System as the test subject.
  The [Project navigation review](#project-navigation-across-design-develop-and-test) covers switching activities with an applied unsaved System edit and a retained Scenario capture.
  The [Develop Build Output review](#target-specific-develop-build-output) covers Build window sizing, cancellation and compiler-error presentation.
  Qualify the remaining settings and recovery workflows.
- **Editable mechanics and fit (partial).** The [CAD authoring tools](../studio/src/construction), [placement review](../studio/src/assembly_ui/placement.rs) and [mechanical graph](../crates/geometry/src/assembly.rs) already support native feature editing, temporary geometry, exact measurement and persistent named Mounts.
  [Schema-1 sketches](../crates/tooling/src/source/types.rs) now support explicit custom planes, exact arc contours, horizontal and vertical constraints, and inner cutouts in one closed material region.
  The [native bracket workflow](#next-vertical-acceptance) now covers in-context sketching, two occurrences of one Component, four exact CAD contacts, tolerance edits with Undo, and independently checked manufacturing exports.
  The [Workshop Rover fit review](DESIGN_REVIEW_EVIDENCE.md#reviewing-and-correcting-a-measured-attachment) traced a collider overlap to its exact connection and repaired it through both Studio and a revision-checked CLI batch while preserving the other placements.
  Qualify that sequence in a single native Project starting with the chassis and its motors, including editable history, gaps and interference after controlled dimension edits, unchanged motor poses, exact export and a saved BOM.
  Each sweep selects one saved exterior profile, and Sketches can also retain line references for endpoint snapping.
- **Typed software and reuse (partial).** [Application composition](../studio/src/powered/build/composition.rs) enforces link semantics and validates existing explicit structural confirmations, while [software check](../studio/src/software_check.rs) extracts real Rust metadata for the normal Develop picker.
  The [wheel reuse review](DESIGN_REVIEW_EVIDENCE.md#reusing-motion-and-odometry-across-wheel-models) qualified the unchanged Motion and Odometry packages on geared wheel assemblies and DDSM115 hubs using Studio and the CLI.
  The [saved Light panel review](DESIGN_REVIEW_EVIDENCE.md#confirming-independent-rust-payloads-in-a-saved-project) carried a connection confirmed in Develop into a managed Studio simulation and verified the typed transfer and all three emitter outputs.
  The [live Controller review](DESIGN_REVIEW_EVIDENCE.md#controlling-a-running-scene-through-public-ports) covers typed commands, State and Event reads, and stale request rejection in a captured free Scene.
  Live control in a Scenario preview remains open.
- **Scene, Scenario and CLI authoring (partial).** [Project Scenario creation](../crates/project/src/scenario.rs), [shared document edits](../studio/src/studio_session/document_edit) and [Scenario execution](../studio/src/scenario.rs) already cover creation, typed connections, validation, exact live save sets and seeded results.
  The [native Scenario environment review](#scenario-environment-and-placement-on-2026-12-01) covers exact pose editing, switching to an independent pinned Scene, and reopening the saved trial after installing a newer Library release.
  The [Workshop Rover qualification](DESIGN_REVIEW_EVIDENCE.md#clean-project-rover-from-the-cli) exercised the clean-Project journey with local and pinned reuse, editable CAD, a deliberate Scenario failure and correction, JSON diagnostics, BOM, print exports and native Studio editing.
  The [independent CLI assembly review](DESIGN_REVIEW_EVIDENCE.md#discovering-attachment-endpoints-from-the-cli) found and resolved the gap between discovering endpoints and completing an assembly.
  The [CLI authoring review](DESIGN_REVIEW_EVIDENCE.md#discovering-behavior-settings-and-starting-a-scenario-test) verified declared Behavior settings, atomic creation of a Scenario with its Rust starter, and the same starter in Studio.
  The [fresh Trail Rover replay](DESIGN_REVIEW_EVIDENCE.md#replaying-the-complete-cli-drive-workflow) used generated help, JSON reports and the starter guide from a blank Project to an editable bracket and a corrected passing straight-drive Scenario.
- **Managed builds and dependency identity (partial).** [System build preparation](../studio/src/powered/build.rs), [VM setup](../studio/src/linux_setup.rs) and [native guest execution](../crates/runtime/src/native/linux_vm.rs) produce and run qualified Pi and Jetson simulation artifacts for the recorded fixtures.
  Build, Run and Test use the managed execution path in Studio and the CLI. [Managed execution cutover](#managed-application-isolation-and-section-analysis)
  Qualify the full Build, Play, Reset, Scenario, camera and captured release workflows on all supported managed targets.
  Generated simulation, Scenario, hardware-check and hardware-build packages now seed Cargo from Project-owned dependency locks.
  The [cold-cache review](DESIGN_REVIEW_EVIDENCE.md#clearing-build-cache-without-changing-project-dependencies) verified identical ARM64 Build and Scenario locks after rebuild and independent ARMv7 simulation, hardware-check and hardware-build locks.
  Qualify a representative package with distinct builder and ARMv7 target requirements.
- **Fidelity and performance (partial).** Studio owns capability preparation and observation, and [geometry](../crates/geometry/src/assembly.rs) owns mechanical lowering.
  A System can use one modeled Battery or an unmodeled external supply, and [generated Behavior callbacks](../studio/src/powered/build/composition/runtime.rs) currently use a one-second logical deadline.
  Pair the existing analytical, Camera, Vacuum and energy fixtures with repeatable full-robot checks for loaded dynamics, sampled RGB and depth validity, sustained transfer, correct work and bounded callbacks.
  Report tolerances against controlled measurements separately from simulation results and measure representative CAD and execution costs before assigning performance budgets.
- **Physical Host admission and operation (partial).** [Package inspection](../crates/host/src/inventory.rs), [local GPIO review](../crates/host/src/gpio_review.rs), [resource leases](../crates/host/src/resources.rs) and [physical application composition](../studio/src/powered/build/hardware.rs) cover local inventory, selection and a synthetic typed GPIO pilot.
  The aggregate physical check now verifies the Driver, Behavior and Controller graph and can compile the generated provider constructor in the supported cases.
  Connect the reviewed local selections to exclusive resource acquisition, qualify authenticated inventory, and verify physical executable staging and cold preparation before an authorized LED test with explicit activation, observation, stop and safe recovery.
  Peripheral, accelerator and prototype qualification require separate evidence on the actual devices.
- **Complete portable release (partial).** [Release admission](../studio/src/release.rs) preserves exact captured applications and matching simulated test evidence alongside the saved Project, pinned dependencies and independently owned participants.
  Studio and the CLI support reference-only linked source with exact restoration paths and checksums, and exclude applications and Scenario evidence that use that source.
  The archive can carry sealed hardware candidates.
  A completed run can supply a report for its exact hardware candidate, declared Host environment and binding file checksums.
  Native Mac and CLI export preserved the same emulated GPIO report.
  The receiving CLI verifies every file recorded in an extracted release, including restored sources.
  The release manifest now records the SDK directory from the same source mapping used to package it. [Release verification evidence](DESIGN_REVIEW_EVIDENCE.md#verifying-an-extracted-project-release)

## 1. Consolidate domain ownership

| Stage | Scope |
| --- | --- |
| Component terminology and format | Rename Device across the SDK, Studio, CLI, source roots, paths, Library and examples |
| Project ownership | Allow zero or one locally owned System and remove multi-System authoring and the `systems/` collection |
| Mechanical ownership | Move System-local Solids, Joints, physical capabilities and Driver packages to integrated Components, migrate covered content, and end nested Systems |
| Component reuse | Support integrated Components with optional Drivers and recursive composite Components with transparent constituent identity |
| System execution | Require exactly one logical Host for an executable System, remove per-program placement and inheritance, and support optional Behaviors and either form of optional Controller |
| Scene and Scenario composition | Keep Scenes reusable and let Scenarios place their owning System in the selected environment |

For the integrated form, retain direct Solids, movable Joints, interfaces, physical capabilities and hardware or simulated implementations of one public Driver contract.
For the composite form, support recursive Component occurrences and mechanical attachments, reject cycles, and keep wiring, Driver settings and software connections on the containing System.
The Scene can give each independent executable System its own logical Host and runtime state.
Inter-System application communication remains outside the v1 Scene contract.
A Scene owns its environment, fixed objects and independent participants, including explicitly referenced external Systems.
The Scenario owns the System under test, its trial placement and any experimental overrides, conditions and assertions.
Free simulation has a separate placement and interaction setup, and each Run owns its frozen capture of the composed world.

The CLI previews saved Components and Systems on the same default ground as **Open Simulation**.
Both entry points use a temporary Scene and the ordinary Run capture.
The live CLI can also start the default-ground preview in an open Studio window and controls or observes it through the owning Project session.
The temporary Scene stays outside the Project authoring interface. [Live CLI preview review](DESIGN_REVIEW_EVIDENCE.md#controlling-the-design-preview-from-the-cli)

The acceptance example is a homemade robotic arm made of existing motor Components and locally authored printable parts.
Insert the composite arm twice in one System.
Verify that both arms use one definition, each motor can be configured and connected independently, and the single Host runs every required Driver.
Verify that both arms resolve their geometry, joints and separate runtime state in free simulation.
Use the same ownership model to insert a purchased integrated arm whose hardware and simulated Drivers expose the same public motion contract.

## 2. Remove excluded product paths

| Remove | Engineering path to retain |
| --- | --- |
| Persistent recordings, replay, Rerun integration and Scenario history | Live viewport, camera frames, bounded native charts and diagnostics, and the current Scenario report |
| Fleet, production Units, operator administration and automatic production activation | Authenticated development targets, safe hardware testing and local System releases |
| Runtime spawning or cloning of active Systems | Pre-placed independent executable Systems and typed passive Scenario interventions |
| Nested System overrides and configuration forwarding | Component occurrence settings owned by the containing System |
| Generic application calls | Typed Command, State and Event delivery with explicit authority and freshness. Scenarios use the System's Controller ports. |
| Studio Assistant, provider management and MCP | Self-documenting CLI and ordinary authored project files |

Persistent recordings, replay, the Rerun dependency, and application-local Scenario history were removed before the domain cutover.
Retain the existing live measurements and explicit export of the current result.
Defer general CAD constraint solving, cross-definition associative geometry, deformable bodies, computational fluid dynamics, detailed electrical modeling and distributed builds or experiments.
The target hardware test executes an immutable candidate and requires deliberate start, stop, and actuation authority.
Retain physical Host authentication, resource checks, failure recovery and command expiry.
Simulation and hardware share the application model and the ordered resolve, validate, prepare, build, initialize, activate, execute and stop lifecycle.
Initialization admits resources before activation grants authority.
Incomplete source remains authorable, and each transaction or preparation validates at its own boundary.
An active execution keeps its captured inputs while the developer edits the Project.

## 3. Qualify SDK reuse and simulation fundamentals

Use one SDK execution model for Drivers, Behaviors and executable Controllers and separate initialization from active command authority.
Reuse the typed ports and settings owned by each package.
Retain independent Rust packages and portable contracts for simulation and hardware.
A Button and Light fixture, differential drive, odometry, obstacle detection, battery management and joint position control should demonstrate end-to-end reuse where their contracts apply.
Use one differential-drive Behavior source against at least two different motor Component models.
Run the same obstacle detection Behavior against equivalent typed outputs from a simulated sensor and an admitted hardware implementation.

Use the shared physics preparation in interactive simulation, headless execution and Scenarios.
Qualify free fall, pendulum dynamics, torque and inertia, equivalence after rigid-body consolidation, actuator speed and power limits, traction and braking, encoder timing and resolution, and valid and invalid depth measurements.
Use controlled fixtures with deterministic inputs and measurable expected values.
Retain the actuator effective-inertia, contact, and energy regressions while reorganizing mechanics.
Qualify physics independently from Component calibration.
Tune built-in capability models using specifications and separate controlled measurements.
Keep modeled sensor output distinct from ideal physical truth.

### Accepted simulation fidelity and capability contracts

The 2026-11-29 refinement settled ownership across the application, Component simulation model and physical world.
Keep geometry, mass and inertia on Solids, mechanical axes and travel limits on Joints, hardware ratings on capabilities, simulation response and measurement parameters on their models, and communication settings on Drivers.
Reuse shared physical properties and operating settings in hardware and simulation.
The application uses the same typed contracts in both environments and receives physical-device or simulated capability measurements through those ports.
Scenarios and authorized diagnostics may observe physical truth separately.

Use built-in configurable models for standard capabilities and the optional custom simulation Driver for specialized contracts.
An integrated Component can mix built-in and custom providers with one authoritative provider per public endpoint.
Custom implementations use typed virtual capabilities to request effects and sample the physical world.
The physics engine resolves physical motion and contacts.

The Library Vacuum Tool Fixture uses a standard Vacuum capability with typed engagement, release and grip status.
Its built-in approximation uses contact eligibility, bounded holding force and an engagement delay, and supports release and grip failure under excessive load.
The application contract stays stable when a more detailed model replaces the approximation.
The UR5e Vacuum System exposes the cup's typed ports through its Controller while sharing the arm's Host and Battery.
Studio provides the Vacuum model editor in Design and shows captured grip, power, force and energy in Run inspection.
The saved [Vacuum pick and transfer Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/ur5e-vacuum/vacuum-transfer.scenario.xml) qualifies contact, grip, lift, carry and explicit release through the UR5e System's public Controller.
Independent truth checks the payload in its collection tray.
See the [native Studio and CLI results](DESIGN_REVIEW_EVIDENCE.md#vacuum-pick-and-transfer).
The [fixed vacuum load bench](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/fixtures-and-terrain/vacuum-load-bench/README.md) exercises the same cup with a load above its modeled holding limit, command expiry, and renewed engagement.
Physical hardware qualification remains open.

Keep Battery capacity, discharge, limits and telemetry on the Component's ordinary Battery capability, with an optional Driver for hardware telemetry.
Individual powered capabilities own their modeled consumption, including idle, active and holding losses where applicable.
The System derives totals by canonical occurrence and automatically associates its powered capabilities with the only Battery in its occurrence tree.
Several Battery occurrences prevent simulation capture, and schema 1 rejects explicit System `<power>` selection.
Standalone Component capture retains local Battery selection or inheritance, and schema 1 rejects the former `shared` and `child` power attributes.
Systems with modeled loads and no Battery capability can capture an explicitly unmodeled external simulation supply.
Studio and the CLI identify this supply, and Battery charge and remaining runtime are unavailable.
Headless reports list canonical modeled Battery storage and the latest debit or charging interval.
The live CLI reads the same Battery observation by its occurrence address.
Captured capability inspection opens Run data without opening an unrelated authored placement editor.
The Battery inspector labels the modeled output limit separately from nominal voltage and estimated draw.
Per-capability power and Host limits still apply.
Report measured, estimated and unavailable values with their provenance.
Defer the electrical wiring editor, multiple independent supplies, computational fluid dynamics and automatic calibration beyond v1.
Component-specific quantitative models, supported timestep limits, and physical hardware measurements still require implementation or qualification. [Current models and limits](PHYSICAL_MODELS.md)

## 4. Build the CAD and mechanical foundation

The Design Workflow Review accepted the Chapter 04A direction on November 29.
Deliver a focused mechanical CAD workflow for robotics, with delivery time guiding the priority of each tool.
Studio must provide first-class parametric mechanical modelling, including a sketch editor and the tools to change and rebuild a part's feature history.
Prioritize contextual viewport sketching, geometric and dimensional constraints for common profiles, named dimensions, and editable feature history.
Use the native tools for typical robot parts and the workflow from a design change through assembly, manufacturing export and testing.
For complex or specialized changes, edit the Solid in an external CAD application, import the revised STEP, and extend it in Studio as needed.
Primitives and imported geometry remain available for creating initial geometry.
Design must align multiple elements during positioning using explicit references.
Align changes placements while attachment remains an explicit Mount operation.
Keep positioning within the authored assembly and its rigid Mount relationships, and preserve Integrated Component ownership of CAD and physical Solids.
The exact first-release constraint and feature inventory still depends on which cohesive robot-design workflows can be delivered in time.

The November 30 refinement makes the independent Sketch workflow the current Design priority.
The rendered Command Bar preview places icons above labels and groups the controls into Solid, Sketch Editing and Mechanics.
The editing context sits above the modeling commands, and Sketch Editing shows the active Sketch name and Finish Sketch separately from the drawing tools.
Expose regular commands directly and use menus for operation variants.
Keep precondition feedback visible for tools that require a saved profile or selected Solid.
The preview's acceptance journey includes drawing multiple profiles, independently finishing the Sketch, using one profile in a Solid, editing the saved Sketch to regenerate that Solid, adding a finishing feature, and reopening the original model.

1. Establish the native editing context, theme-aware viewport, immediate Component naming, blank Sketch canvas and visible drawing tools.
2. Move Sketch ownership into the integrated Component and resolve stable Sketch and profile references into worker recipes.
   Qualify an independent Sketch save and reopen before using it in a Solid.
3. Separate Finish Sketch from Extrude and Revolve.
   Add Sketches to Structure, support multiple selectable profiles and validate dependent Solid regeneration as one authored change.
4. Qualify the full journey at compact desktop size in both themes, including undo, reopening, accurate feature history, and an exact face.

The first native increment started from an empty System in Light and Dark.
The initial screenshots showed a dark Light-mode viewport, a low-contrast projection label, a draft title that looked like secondary metadata, and a seeded rectangle presented as if it had already been drawn.
The revised viewport, projection label, and introductory card use the active theme.
The card keeps all three modeling entry points on one row at normal desktop width, and **Editing Component 1** makes the transition visible above the viewport tools. Light Component Design
The revised Sketch screenshot showed the blank grid and part-sized origin framing, with all drawing tools and Cancel visible beside the Sketch Palette.
Light review drew a 45 × 22 mm rectangle, prepared a 12 mm extrusion, placed the Solid, and finished and saved the Component.
Dark review drew a 21 mm circle, prepared a full Revolution, and saved its distinct CAD Timeline entry.
An earlier metre-scale Revolution hit the worker memory budget and preserved the draft, which led to the part-scale initial framing for an empty Component. Dark Revolution
Both test instances were closed after the review.

The linked Sketch increment gives integrated Components independent Sketches with stable profile IDs.
The Solid command bar offers Extrude and Revolve when selection supplies a compatible closed profile.
Finish Sketch saves the drawing without creating a Solid, and reopening a Sketch edits the original source.
Changing a consumed profile or a shared CAD parameter proves the affected Solid recipes before applying the source change.

In Dark, the native app saved a Sketch with rectangle and circle profiles, built an extrusion from the rectangle, and rebuilt it when its width changed to 65 mm.
A through-hole remained in the feature history after saving and reopening the System.
The reopened Sketch displayed the exact width as `0.065 m`, and pressing Return on the canvas kept the pending Hole editor open.
In Light, the native app saved a circle as an independent Sketch and used it to create a full Revolution.
At 1280 × 800 and the compact 1024 × 640 content sizes, the Sketch controls and Finish Sketch stayed visible. Compact Light Sketch
The first walkthrough left the camera too far from the saved geometry and rounded small metre values in the inspector.
Studio now retains useful profile framing after Finish Sketch, frames a newly created Solid, and displays small lengths with enough precision for part-scale work.
The compact review also clarified the two cancel actions and replaced repeated feature names in the timeline with readable operation names.
The viewport context menu initially fell behind Properties, and selecting the Solid moved the face away from the original click.
The menu now opens above Properties and captures the original view ray before selection changes the viewport.
Native review placed a Sketch on the extrusion's exact top face at `0.012 m`, and one Undo removed the new Sketch while retaining the original feature history. Dark Sketch on an exact face
Sketch Editing supports dashed construction lines with editable endpoint coordinates and endpoint snapping.
**Finish Sketch** stores the lines with their owning Sketch, and sweeps use only the selected closed profile.
**Project Reference Line** captures two exact points from visible assembly or temporary references and projects them into the active Sketch plane.
The projected endpoints are editable coordinates and create no dependency on the reference.
In native Studio, a fresh in-context Component captured one point from each motor, then snapped a circle center to the first projected endpoint and saved the Sketch.
The saved coordinates matched exactly, and both motor placements were unchanged.
The initial palette placed the projection action close to the plane field.
The revised palette adds space between the action and plane fields, with both visible at the minimum window width.
Escape canceled the first pick while keeping the Sketch open, and the review copy was closed.
In Dark Studio, a guide-only Sketch saved and reopened with Extrude and Revolve disabled and the edited endpoint at `0.065 m`.
After reopening, a rectangle snapped to the edited endpoint, and the saved rectangle corner matched both guide coordinates.
In Light Studio at the minimum window width, Finish Sketch and all four endpoint fields remained visible, and the saved circle center matched the guide endpoint exactly.
The first native review exposed wrapped help and ambiguous coordinate labels.
The revised palette uses a shorter hint, explicit Start and End coordinate labels, and space between the coordinate rows.
Reopening an unchanged Sketch now keeps the Project clean, and Quit still offers to return to editing when an actual change is pending.
Returning to the original value cleared the draft status, and both native review copies were closed.

Linked Extrude and Revolve show an exact 3D candidate before applying the feature.
The viewport keeps the candidate separate from authored Solids and removes it when the input changes or becomes invalid.
The operation shows its settings in **Parameters** and labels the ready viewport **3D Preview** beside the camera controls.
World axes are hidden during the operation so they do not obscure the candidate.
The compact error shows a recovery hint, with the original worker diagnostic in **Details**.

In Dark Studio, the initial native review selected the rectangle in a saved two-profile Sketch.
Zero depth disabled **Create Solid**.
Changing 12 mm to 8 mm updated the preview, and saving produced one Solid with a depth of `0.008 m`.
In Light Studio at the compact window size, changing the revolution from 360° to 180° updated the preview.
Moving the axis across the profile disabled **Create Solid**, and a 50 mm axis offset recovered the preview.
The final compact review confirmed that the recovery hint and **Details** fit without scrolling and that the corrected 180° candidate remained visible with its parameters and primary action.
The first status label covered **Navigate** when the result appeared.
The revised toolbar places the label beside the camera controls, and the final compact review opened the navigation menu with a ready preview.
**Cancel** left the source byte-identical.
In Dark Studio, a Boolean cut from the saved circle showed a bore through the preview of the existing extrusion.
Cancel returned to the single authored extrusion without adding the cut.
Both native review copies were closed.

The exact CAD worker regression verified that stale preview results could not apply and detached preview geometry stayed out of the authored viewport body list.
Apply reused the same prepared asset and created one Undo action, and Cancel restored the opening camera.

The Sketch now saves open line and circular arc paths alongside closed profiles and construction geometry.
Each pair of adjacent segments shares one authored vertex.
Open paths remain editable in the Sketch Palette and provide snap points without changing any linked Solid.
The first native review showed an inactive **Finish Sketch** beside **Finish Open Path** and tinted every segment alike when editing one.
The contextual primary action now switches between finishing the path and finishing the Sketch.
Clicking a path segment selects its coordinates and highlights that segment in the viewport.
While a path is in progress, the palette shows the drawing instructions and Dimension is disabled.
At 1280 × 800 in Light Studio, a line and arc shared an edited vertex and reopened with the same coordinates.
A second path snapped to the saved arc endpoint, and the saved coordinates matched exactly.
An exact Extrude preview and applied Solid used the rectangle from the same Sketch.
Escape discarded an in-progress path and kept the Sketch open.
Studio was closed after review.

**Trim** previews and removes the clicked span between analytic line and circular intersections.
Open paths can split into two paths, and an independent closed boundary can open into one editable path.
Existing guide lines, linked Solid profiles and cutout boundaries can define intersections while retaining their authored geometry.
The native Light review at 1280 × 800 removed the middle of a line between two guides, removed half a circle and opened a rectangle.
The untrimmed guides and the Solid's linked profile were unchanged in the saved source.
Escape ended Trim while leaving the Sketch open.
One Undo restored all three boundaries and Redo restored the trimmed paths.
The Sketch Palette now describes how to preview a trim, and the toolbar uses the scissors from the design reference.

Studio automatically recognizes simple closed contours when authored paths meet at their ends.
It preserves circular arcs and compatible coordinate expressions, leaves unrelated paths available, and inserts strictly enclosed, disjoint cutouts.
To protect existing feature inputs, a boundary drawn inside a linked exterior stays independent and can be used as the input for a separate Cut.
**Create Profile from Paths…** remains available for explicitly selecting the paths to combine into one closed contour.
Choose paths in the viewport or the Sketch Palette and review the outline before creating the profile.
The first native review exposed an unclear prompt when an unrelated path was selected, and internal vertex markers competed with the path endpoints.
In the final Light review at 1280 × 800, the prompt explained how to recover and only the selected path endpoints were marked.
Escape returned to Select and left the saved Sketch intact.
The native workflow closed a trimmed rectangle and a semicircle, and one Undo after finishing the Sketch restored the input paths.
Both profiles produced exact Extrude previews and were saved as separate Solids alongside the original linked Solid.
An independent STEP import verified one valid solid in each export and matched the dimensions and volumes of the rectangular and semicircular extrusions.
The review copy of Studio was closed after use.

**Extrude** and **Revolve** now use a profile selected directly in the viewport or open an explicit profile selection step.
**Frame Profiles** fits the available outlines and leaves the orientation control clear in the compact layout.
The palette supports explicit selection where regions overlap, and a cutout does not count as selectable material.
The first native review showed both an inactive framing button before selection and an obscured corner at the minimum window size.
The final Light review at 1024 × 640 confirmed visible outlines and controls, a readable profile name, and a preselected stepped section opening directly in Revolve.
The native workflow saved a perforated plate from Extrude and a flanged adapter from Revolve, preserving the original Sketch.
An independent STEP import verified one valid solid in each export, matching the designed dimensions and calculated volumes.
The flange STL and 3MF were closed meshes with a through bore, a maximum extent deviation of 0.025 mm and a volume difference of 0.056% from STEP.
Cancel returned to the saved Sketch without an authored edit, and Studio was closed after review.

**Revolve** now keeps exact arcs and inner cutout boundaries in the saved Sketch for both standalone and Boolean operations.
The first crossing review showed a small perspective outline beside the diagnostic without a visible axis.
The face-on correction view shows the labeled dashed axis beside the offset field, while **Frame Profile** restores the view and **Create Solid** stays disabled.
The final Light review at 1024 × 640 showed the crossing at 73 mm even though the arc's authored points were all below the axis.
Entering 50 mm restored the exact 3D preview, and Create, Undo, Redo and Save preserved the linked Sketch.
A separate native 180° preview exposed both openings of the channel generated from a circular cutout, and the saved STEP matched its calculated volume.
The profile caption identifies the cutout count when the preview angle hides the channel and keeps the count with its label at 1024 × 640.
An independent STEP import confirmed the curved boundary, designed dimensions, volume, centroid and rotational symmetry of the inertia.
The prior mass integration placed the centroid off the axis and produced unequal radial moments on the same symmetric geometry.
The worker now adapts integration for centroid and inertia as well as volume.
The CAD CLI checks also covered the rotated custom plane, partial sweeps, cutouts, Boolean subtraction and rejection of an axis crossing between authored points.
Studio was closed after the native reviews.

**Fillet** and **Chamfer** now let the engineer select several visible straight base edges on the target Solid.
The first L-bracket review showed a technical plane menu with no viewport selection from the toolbar.
The updated tool highlights the exact selected segments and hides the plane inputs behind **Select by Reference**.
The next review showed thin highlights and unnecessary coordinate digits in the list.
The revised viewport uses a stronger selection stroke and the rows expose coordinates on hover.
An exact, temporary 3D preview precedes applying the feature, and the CAD Timeline changes only after confirmation.
At 1024 × 640 the first compact layout hid the dimension as edges were added and showed a raw worker path when a build failed.
The dimension now stays above the list, and a concise recovery message leaves the full worker diagnostic available under **Details**.
Opening the tool before making a selection keeps the document clean.
Starting from a saved 70 × 52 × 18 mm L-profile extrusion, native Studio selected two outside edges and applied a single 2 mm fillet with two references.
One Undo removed both rounds and Redo restored the feature before saving.
Reopening preserved the fillet, and a second native session added a 1 mm chamfer to the lower edge after recovering from an invalid two-edge selection.
Canceling a rebuilt chamfer preview kept the existing fillet and left the saved source unchanged.
CadQuery OCP reopened both STEP exports as single valid closed solids with the designed extents and two cylindrical surfaces of radius 2 mm.
The 3MF exports were closed, oriented meshes with matching extents.
Studio was closed after review.

**Shell** now opens from the **Solid** toolbar and supports selecting several visible planar base faces directly in the viewport.
The first native review located Shell in Solid properties and reproduced an unresponsive face click while the task required signed local sides.
The updated tool outlines each selected opening, keeps the wall field above the selection, and retains **Select by Side** for openings outside the current view.
At 1024 × 640 the projection control covered the face outline, so it moved to the viewport toolbar for compact CAD selection.
The repeated review confirmed visible outlines, legible resolved lengths, and an inline recovery message after rejecting a 30 mm wall.
Cancel kept the original sketch extrusion intact, and **Add Shell** applied one feature after the exact preview.
In Studio, editing the named `wall` parameter from 2 mm to 3 mm rebuilt the saved 72 × 40 × 24 mm enclosure.
Independent STEP and 3MF checks confirmed the outer dimensions, one closed solid or mesh per file, and the calculated volumes of 15,264 mm³ and 21,996 mm³.
Independent STEP classification also confirmed the four walls and bottom at both thicknesses and the open top.
Studio was closed after review.

**Hole** now places the center on a visible planar CAD base face and outlines the proposed diameter in the viewport.
The first native review showed unsaved edits as soon as the command opened, a viewport click left the coordinates unchanged, and the only primary action applied the feature.
Opening Hole now keeps the document clean until an input changes, and **Preview Hole** builds the exact cut before **Add Hole** applies it as one Undo action.
The compact review at 1024 px wide exposed a hidden diameter and an unsupported diameter glyph.
The final layout keeps diameter and depth above the scrolling placement controls and uses a short preview summary with plain text, the selected side and the coordinates.
The recovery review rejected a 70 mm diameter, kept the correction and preview actions visible, and rebuilt the cut at 6 mm.
Cancel kept the source and Timeline unchanged, and Undo and Redo removed and restored the applied through hole before Save.

Direct STEP import now places a closed CAD Solid with the original file recorded as its package-owned base.
The baseline import left Hole disabled after placing the same supplier plate.
The corrected workflow started with an empty Component, placed the STEP, saved and reopened the CAD base, then added a 6 mm through hole and a 6 mm blind hole with a 3 mm depth.
Independent STEP and 3MF checks confirmed the 90 × 44 × 8 mm extents and one closed solid or mesh per file.
The original STEP bytes were preserved, the original 8 mm through hole stayed open, and independent STEP classification confirmed the new through hole and blind floor.
PrusaSlicer reopened the final 3MF at 90 × 44 × 8 mm as one manifold part.
Studio was closed after review.

**Pattern** and **Mirror** now carry the selected CAD Timeline feature into separate commands with exact previews.
The baseline opened a dirty draft and applied copies directly from a shared repeat form.
Opening either tool now keeps the document clean, and confirming writes one feature and one Undo action.
The first compact review hid the spacing field below the recovery message.
The revised layout keeps count and spacing or sweep angle together above the scrolling controls, and exposes the pattern axes as direct choices.
The worker reported position 3 for a 100 mm pitch that put a copy outside a 180 × 100 × 6 mm deck.
The native workflow started with the sketch extrusion and two saved seed holes, selected the mounting hole from the Timeline, and generated four positions with a 40 mm named pitch.
Undo and Redo removed and restored the whole row, and Mirror used the same seed across the XZ plane.
The circular variant needed a more direct axis selector, so the final panel exposes X, Y and Z and starts circular patterns around Z.
Studio previewed a two-position 360° pattern of the pilot hole around Z, and Cancel left the saved Timeline intact.
Editing `pitch` from 40 mm to 35 mm in Studio rebuilt the same saved linear pattern without moving either seed or the mirrored hole.
Independent STEP measurements confirmed the four row positions changed from −60, −20, 20 and 60 mm to −60, −25, 10 and 45 mm, with six through holes in each export.
PrusaSlicer reopened the final 3MF as one closed 180 × 100 × 6 mm part.
Studio was closed after review.

The grouped CLI edit schema now exposes `add_cad_repetition` for linear patterns, circular patterns and mirrors.
The edit resolves the Solid and earlier active feature in the owning Component and uses the same authored operation as Studio.
The grouped geometry check rebuilds the exact edited Solid, reports invalid positions, and rejects an invalid whole group before applying it.
`cad inspect` reports the reference feature, placement, and both the authored and evaluated values of length expressions.
The Mac review created the starting extrusion and mounting hole through the CLI, then applied the row, mirror and circular pattern to the open Project through the live Studio session.
The invalid group reported position 3, and the valid dry run, live apply and saved inspection agreed on the candidate revision.
All three repetitions and the additional seed returned together with Redo after one Undo, and the original XML stayed in place until Save.
In the first native review the last operation was clipped at the right edge of the Timeline.
The revised Timeline uses narrower steps and scrolls to the newly appended operation when it enters the current history.
At 1024 px wide all three newly authored repetitions were visible without manual scrolling, and the horizontal bar still returned to the base and first holes.
Independent STEP and 3MF checks confirmed seven through holes at the designed centers and one closed 180 × 100 × 6 mm part.
PrusaSlicer reopened the 3MF as one manifold part at the same dimensions.
Studio was closed after review.

The grouped CLI edit schema now accepts `add_cad_edge_treatment` for fillets and chamfers and `add_cad_shell` for open shells.
`cad pick` returns signed base-edge or base-face references in the Solid's local frame along with the owning definition's revision.
A saved STEP-base review returned the two endpoints of a straight edge and the planar top face of a package-owned part.
`cad inspect` reports the saved references and the authored and evaluated length of each finishing dimension.
A two-Component group added two 2 mm rounds and a 1 mm bevel to the Deck and opened the top of the Enclosure with 2 mm walls.
Changing the wall to 25 mm rejected the entire group in both the saved and live paths.
Dry run and live apply agreed on the candidate revisions, and the XML stayed unchanged until Save.
Undo and Redo removed and restored the group in Studio.
The first native review exposed only the dimension in CAD Features.
The panel now lists the selected signed edge planes and local segment position or the named opening face, and uses the same operation names as the Timeline.
The first cold opening also left the Deck too small to inspect if a Timeline operation was opened before its geometry arrived.
The feature editor now carries the pending frame request to the selected Solid, and the native review with delayed geometry confirmed the model fills the viewport when it arrives.
Independent STEP measurements confirmed the radii, bevel, floor, walls, and open top.
PrusaSlicer opened the two 3MF exports as single manifold parts at 72 × 40 × 16 mm and 60 × 38 × 24 mm.
Studio was closed after review.

The grouped CLI can now save independent Component Sketches and parameters, create a Solid from a named closed profile, and append or edit exact Boolean extrusions and revolutions.
`cad inspect` lists the editable Sketch records even before a Solid exists, and reports the linked dimensions and mode in a Solid's history.
An independent Sketch round trip left the original source revision unchanged.
The adapter review saved a dimensioned axial section and a separate custom plane, then created the flanged body, added a collar, cut a counterbore and trimmed the assembly-facing face with an intersection.
The saved path rejected a missing profile, and both saved and live paths rejected an axis crossing before applying the candidate.
The dry run and live apply produced the same revision, one Undo removed the four operations while retaining the Sketches, and Redo and Save restored the same source.
In native Studio at normal window width, the first live Solid initially stayed at the empty Component's scale and the profile label named only its Sketch.
Studio now frames the first Solid, shows the exact profile, keeps the closed-profile count visible in Structure and indicates how to build from a saved profile.
A native Revolution preview now starts on the Sketch origin, producing the expected flanged body at zero offset.
At 1280 points the complete model and actions were visible.
At 1024 × 640, the compact Timeline keeps all four operations visible and the revised feature panel keeps its linked profile, depth, editing actions and footer available together.
Independent STEP measurements confirmed the 23 × 40 × 40 mm adapter, the flange, collar, bore, counterbore and trim.
PrusaSlicer opened the 3MF as a single manifold part with both tessellated diameters within 0.02 mm of the exact 40 mm dimensions.
Studio was closed after review.

The grouped CLI now edits feature lengths, suppresses or restores operations, and removes operations from the Solid's ordered history.
`cad inspect` lists the editable length fields and dependent copies, and the same source and exact geometry checks apply in Studio and the CLI.
The saved path rejected an unsupported length field, removal of the base and changes that would leave a Mirror without its source.
Both saved and live paths rejected a bore outside the stock before applying the group.
The first native review showed enabled actions that were guaranteed to fail, a diagnostic that followed the user to the next feature, and an inspector that closed after suppressing the Mirror.
The revised panel links sources and copies, explains the required order, keeps the operation selected, and clears diagnostics when changing the selection.
The clean panel follows CLI applies and Undo or Redo while keeping transformation handles out of the viewport.
At 1280 × 800, the diameter changed from 8 to 10 mm in place and followed Undo and Redo.
At 1024 × 640, the source link, the restore instruction and the footer were visible together, and pause icons kept both suppressed feature names readable in the Timeline.
The native workflow restored the source before its copy, then removed the Mirror through the CLI and verified Undo, Redo and Save.
Independent STEP measurements confirmed the resulting 120 × 60 × 8 mm plate with one 10 mm through-hole at the original location.
PrusaSlicer reopened the 3MF as one manifold part.
Studio was closed after review.

Studio and the CLI use managed Linux for Build, Run and Test.
Driver settings discovery uses Describe for simulation and reads the hardware Provider's settings from a compiler object for a hardware-only Driver.
The runtime, first-party SDK guest exports, compiler target, and obsolete artifact format have been removed.
The checked-in Rust dependency locks still record platform alternatives supplied by third-party packages.

On Apple silicon, the managed default ran Scenario Basics without a subject Host and passed all three checks.
Button Indicator completed 114 free simulation steps and passed all three checks at each of seeds 7 and 11.
With Cargo absent from the release command's path, the sealed ZIP kept the exact standalone application, tested application, Scenario executable, both sets of Cargo lockfiles, and report.
The test runner and both applications were ARM64 ELF files with their executable permissions preserved.
Interrupting a test retired the Scenario and subject processes when the subject callback was deliberately stalled.

In native Studio, Develop built the virtual ARM64 application and showed **Current** with its Rust target and simulation step. Managed Build Output
The first Test Runner review found inconsistent environment naming and clipped source actions.
The final layout uses the Scenario title, shows the same Managed Linux name during setup, and fits the test source actions above the footer.
The projection control stays legible against simulation lighting.
Native Test then completed Button Indicator in the viewport and showed all three passing assertions. Managed Test Runner Managed Scenario result
Both application copies were closed after review.

- Integrated Components can own schema 1 Mounts on exact local Solids with numeric Solid-local poses or a retained CAD Box face and anchor.
  Composite Components expose Mounts through explicit exports on direct child occurrences.
  Each successive Composite owns its own export, and the saved source closure rejects missing or inaccessible targets.
  A grouped CLI edit added a leaf Mount and two successive exports, and `system validate` resolved two placements of the same Composite to distinct Solid addresses and System poses.
  Invalid rotations and export references left the saved Project source unchanged.
  Design authors local Mounts and direct child exports from Structure and renders each selected Mount's frame at its resolved Solid.
  In native Studio, a 25 mm local offset saved and reopened as `0.025 m`, and the Composite picker offered only the child's public Mount.
  Undo restored both fixture definitions byte for byte.
  Rigid attachments can preserve both public Mount names and their local offsets in schema 1 source.
  A grouped CLI transaction created leaf Mounts, exported them across two Composite boundaries, and attached two separately placed occurrences while preserving their solved poses.
  Source validation identifies the attachment record and the exact endpoint when its public Mount is missing.
  In native Design, **Connections → Add → Connect Mounts** accepts a fixed and a moving Mount, previews matched frames with optional flip and twist, and reports overlap before **Attach**.
  Its foreground markers keep the published frames visible on back faces and at the aligned contact while respecting the visibility of the owning Solids.
  **View → Mount markers** toggles exact accessible frames during ordinary Design inspection.
  Native macOS review displayed both fixed Mounts and the Composite's exported Mount, including its occluded back face, while keeping its private leaf Mount hidden.
  The connection task displayed its automatic markers with the passive overlay off, and neither interaction changed the authored bytes.
  The preview moved a Composite and its attached marker together while keeping the fixed Component in place and leaving saved source untouched.
  Attach and Save preserved the Mount names and matched world frames, and one Undo and Save restored the original source byte for byte.
- **Align Origins** moves selected Solids or Component occurrences along an active-definition axis with a fixed reference and signed offset.
  **Align to Plane** uses an exact planar face and a point on each of one or more moving parts, shows signed movement beside the viewport, and applies the placements in one Undo action.
  [Native assembly review](#plane-alignment-and-bracket-fit-on-2026-12-01) and [grouped CLI review](#exact-plane-alignment-from-the-cli-on-2026-12-01) cover a fixed chassis and two loose brackets.
  An offscreen workflow aligned independently placed linked Component occurrences against a local CAD face and preserved their rotations, attachment, and linked source.
- **Source → Replace Component…** changes one eligible direct Component occurrence in the Project System using a saved Component or an exact installed pin.
  Studio and grouped CLI edits use the same source and geometry admission, including the affected named Mounts, any forwarded primary and the replacement subtree's exact geometry.
  An editable derivative of the installed Library Component can retain direct Solid attachments when the referenced geometry, poses and attachment records are unchanged.
  Geometry imported from a file is checked against the exact asset bytes in the original Library source.
  The Collector trial installed an editable chassis with a new camera datum, preserved the 15 System attachments and passed all ten Scenario assertions at seed 7. [Chassis replacement review](DESIGN_REVIEW_EVIDENCE.md#installing-the-editable-collector-chassis)
  Native macOS review refused a missing connected Mount, applied a compatible Composite through the occurrence's Source menu, and showed the new geometry with the existing connection.
  Save changed the Component reference while keeping the occurrence identity, pose, primary and exact connection frames.
  One Undo followed by Save restored the original System bytes.
  The saved CLI accepted a compatible Project source and an exact Library pin and rejected a moved Mount, wrong source revision, invalid GLB, lost primary and hardware interface without changing the original Project files.
  A passive replacement resolves affected design-linked Behavior and Controller settings against the proposed assembly.
  Native review showed the candidate CAD length, cylinder radius and Solid-origin distance before Apply, and inspection after Save returned 22 mm, 17 mm and 266.27 mm respectively.
  One Undo and Save restored the original System bytes.
  Grouped CLI edits also validated a newly bound parameter and refused missing parameters, missing Solid origins and a radius bound to a box.
  For a wired integrated Component with supported built-in simulation providers and a separate virtual Host, Studio and grouped CLI edits check the candidate System's existing typed connections.
  On macOS, the review refused Apply after a change to a compiler-read Rust input and left the System unchanged.
  A fresh review applied the compatible source, Save matched the grouped CLI result byte for byte, and one Undo and Save restored the original Project source.
  The grouped CLI rejected same-named but nominally different command and State types and a missing Button simulation mapping without writing source.
  It produced matching dry-run and Apply revisions for the compatible candidate.
  Replacement involving physical connectivity, an occurrence that owns the System Host, or a Driver outside the supported mapped simulation scope remains open.
- Extend the existing isolated Open Cascade worker.
  Rust owns source, feature history, material assignment, authoring transactions, and rebuild decisions.
  The worker evaluates B-rep geometry and returns bounded derived data.
  Studio enforces subprocess deadlines and Unix output limits, monitors the macOS memory footprint, and applies the Linux address-space limit.
- Store an ordered feature definition with the authored Solid in schema 1 XML.
  The source and worker path evaluates a box, package-owned single-solid STEP, sketch extrusion, or sketch revolution as the base.
  Ordered features include through and blind holes, base-edge chamfers and fillets, Boolean extrusions and revolutions, and inward shells with one or more selected openings.
  **Hole** selects a planar base face and previews a through or blind operation at an explicit local center before **Add Hole** writes it to the Timeline.
  A disposable Studio edit built exact bores on +Z and −X, rejected a blind hole deeper than the stock, and undid the additions in order.
  **Add Fillet** and **Add Chamfer** create one operation from an accepted exact preview for several selected straight base edges using signed plane pairs and optional segment coordinates.
  The Design viewport context menu can select the first edge from the exact CAD geometry and records an interior coordinate to distinguish split base segments.
  A disposable Studio edit rounded two edges and chamfered two others around an existing bore, exported one closed Solid, and rejected two references that selected the same physical edge.
  **Shell** selects surviving planar base faces as openings and previews the exact inward offset using a wall thickness or named length parameter.
  **Add Shell** records the accepted candidate as one operation with the selected signed local sides.
  Exact exports of a tray and a sleeve matched their calculated volumes, and an oversized thickness failed at the named feature without exporting geometry.
  Run preparation checks the revision of an external base and retains the evaluated geometry in the active capture.
  Solid-local rectangle, circle, and polygon sketches support explicit lengths and unit-aware expressions over local parameters.
  **Edit CAD Parameters** in Solid properties adds or changes a Solid-local named length expression and rebuilds the full CAD history before applying it as one Undo action.
  **Edit Sketch Extrusion** can use expressions for rectangular and circular dimensions and extrusion depth.
  An expression can replace a literal of the same current length and link the dimension to later parameter changes.
  A disposable transaction linked a 60 mm dimension without changing the geometry key, then rebuilt it at 80 mm after changing the named parameter.
  The rebuild validates dependent dimensions, identifies manual mass properties affected by a changed feature, and verifies the exact revision of a package-owned STEP base before applying.
  Existing design-linked settings keep their named references and resolve the newly evaluated values on the next preparation.
  A disposable Studio transaction changed a plate from 60 mm to 80 mm and undid the exact source change.
  It rejected a change that placed a cutout outside the plate and rejected a STEP base changed after preparation.
  Mirror and linear and circular patterns reference earlier holes or Boolean sketch operations by feature ID.
  **Pattern** and **Mirror** preselect an active source feature from the Timeline and apply one Undo action after exact preview.
  A disposable Studio edit matched the expected bore volumes for a mirror, signed linear spacing, and a negative circular sweep and rejected an overlapping copy without changing source.
  The grouped Project CLI uses `add_cad_repetition` for the same three operations and validates their exact geometry before applying the batch.
  `cad inspect` reports the saved placement and its source feature for follow-up edits and independent verification.
  The grouped Project CLI uses `add_cad_edge_treatment` and `add_cad_shell` to apply the same exact finishing operations to an explicitly named CAD base.
  The saved `base-edge` and `base-face` picks return references that the CLI can pass into those operations.
  **Edit CAD Features** can suppress or restore a non-base operation while retaining its authored history.
  The same editor can remove a non-base operation after checking explicit dependents and rebuilding later geometry.
  A removal keeps the authored sketches and becomes one Undo action.
  A disposable removal kept the cut's sketch and rejected deleting an earlier add operation when that would leave a later cut without material.
  The same editor changes hole, edge treatment, shell, Boolean extrusion, and linear pattern lengths using expressions.
  **CAD Timeline** stays available for the active Component and shows the selected or last viewed CAD Solid's own history.
  A native two-Solid review switched from Front plate to Rear plate, kept Rear plate's history visible while selecting the fixed Joint, and opened the rear bore with its saved 8 mm diameter.
  A timeline step opens the existing feature editor on that operation.
  Return with the viewport or Structure row focused keeps an open CAD Features editor in place.
  For base and Boolean sweeps, **Edit Sketch** opens the sketch in Design and shows any other operation using it.
  A disposable Studio edit changed a secondary cut, preserved its sketch offset and untouched dimension expressions, rebuilt its mirrored successor, and undid the source change.
  A disposable edit resized an exact bore and changed its repeat spacing together, rejected a bore beyond the stock, and undid both valid dimension edits together.
  Active mirrors and patterns require an enabled source operation, and each edit rebuilds the exact Solid before applying one Undo action.
  A disposable plate exported with three, one, zero, and one cylindrical faces as its pattern and bore were suppressed and the bore was restored.
  An invalid suppression named both the dependent pattern and the source bore and produced no export.
  Extrusions and revolutions support Boolean union, subtraction, and intersection with the current stock.
  Studio authors a Boolean sketch and its operation together in an existing CAD Solid, with explicit local placement and an exact rebuild before one Undo action.
  A disposable Studio edit matched the exact volumes for Add, Cut, and Intersect and left source and Undo unchanged after an empty intersection.
  Keep dimension-driven sketch authoring, direct face and edge selection, and multi-selection in the v1 CAD scope.
  The sketch editor and direct modeling will edit the same feature history and support preview, editing, suppression, removal, and Undo.
  The source and worker support Solid-local sketches on principal or explicit custom planes.
  Studio can dimension, place and edit rectangle, circle, polygon, and contour extrusions using a principal preset or an explicit Solid-local plane origin and XYZ rotation.
  **Sketch Revolution** and **Edit Sketch Revolution** use the same preparation and Undo path for rectangle, circle, and polygon profiles.
  A revolution uses an in-plane axis, a signed perpendicular length or expression, and an angle greater than 0° and at most 360°.
  A disposable Studio edit created a full ring, halved it by setting 180°, matched both exact volumes, and undid both operations.
  Polygon sketches show an outline and support adding, removing and dimensioning their ordered vertices.
  Contour sketches show ordered line and circular arc segments with selectable start and through point coordinates.
  The orthographic Design viewport and Sketch Palette support direct polygon and contour point dragging, alignment guides, and snapping to sketch coordinates.
  New sketches can draw rectangles and circles, and extrusion sketches can draw closed loops of straight segments and exact circular arcs.
  Straight contour segments save horizontal or vertical constraints, with one authored coordinate shared by each linked group.
  A disposable L-bracket rebuilt from 14,000 to 19,500 mm³ after one named width changed, and a viewport drag moved a linked literal coordinate while preserving the group driven by that width.
  An offscreen gesture verified preserved expression axes and rejection of a collinear arc after snapping.
  The editor can split either segment type and preserves untouched coordinate expressions when editing the source.
  Sketch Extrusion on Face captures an exact planar face of a visible local Solid and places the new extrusion using that numerical plane and position.
  Edits on either plane type validate and rebuild the complete Solid before applying one Undo action.
  Assembly Reference shows neighboring assembly geometry as a read-only overlay while editing an integrated Component occurrence.
  Sketch Extrusion on Reference Face captures a neighboring planar face into the open Component using the same numerical plane and position as local capture.
  **Load Temporary Reference** also opens a frozen read-only snapshot of a saved Component or System independently of the current assembly.
  The read-only snapshot stays outside Project source and Run capture, and planar picking uses its separate identity and immutable geometry.
  Multiple temporary references can be loaded, refreshed, framed, and removed independently.
  A disposable workflow captured a CAD face after its reference file had disappeared, cleared the reference, and saved and reopened only the new Solid at the captured numerical placement.
  **Measure Distance** measures between picked points on local or reference primitives and exact CAD or STEP surfaces without changing the Project.
  An offscreen Design workflow measured 80 mm between a local Solid and a temporary CAD face, then invalidated the result when the reference was removed.
  Both face workflows accept rectangle, circle, polygon, and contour profiles.
  Editing an existing circle preserves its center, plane offset, feature IDs and untouched length expressions.
  Polygon edits retain untouched coordinate expressions even when a different vertex is inserted or removed.
  Authored contours can combine straight segments and exact circular arcs in base and Boolean extrusions.
  Open Cascade checks edge validity and closed planar geometry before admitting the Solid.
  A 10 mm radius D profile extruded 5 mm matched its analytic volume and exported circular STEP geometry.
  Base and Boolean extrusions admit one exterior with up to eight internal cutouts.
  Studio can add, edit, and remove cutouts for base extrusions and shows the exterior and the selected cutout in one sketch preview.
  The editor applies the rebuilt extrusion as one Undo action and retains untouched dimensions and expressions.
  A parameterized plate exported as one Solid with two exact cylindrical bores on both principal and custom planes.
  The worker rejected cutouts that touched or crossed a boundary, lay outside the exterior, or nested.
  A saved Sketch can hold construction lines alongside its independent profiles.
  Construction lines are drawing references outside the material regions passed to the CAD worker.
- Automatic mass properties use the existing STEP preparation path for one closed solid with a uniform material.
  The worker provides the volume, center, and inertia from the captured source.
  Studio applies the material density and Solid import frame.
  Explicit STEP replacement flags existing manual mass properties for review and reports them in fresh Run and Scenario setup.
- Use feature provenance and geometric selectors for local B-rep references.
  A chamfer or fillet reference selects a straight base edge by two signed local planes and follows it through operation history.
  One chamfer or fillet feature applies a shared dimension to one or more selected edges.
  Resolve the entire selection against the same preceding shape and reject the feature if any edge is missing, ambiguous, or selected twice.
  Shell openings select surviving planar base faces by signed local side and report missing or ambiguous matches.
  Blind holes use the same planar face references and require material beyond the specified floor.
  Rebuild unambiguous references automatically.
  Report multiple matches and their spans so the author can choose a segment with an explicit coordinate.
  Report a missing target as an invalid feature.
  Query exact faces, edges, and circular bore openings from a ray against the same evaluated geometry used for STEP export.
  `cad pick` exposes this query in Solid-local coordinates.
  **Clearance** and `cad clearance` use the same exact minimum-distance and common-volume query for an explicit pair of Solids. [Native and CLI review](#clearance-before-attachment-on-2026-12-01)
  Block preparation of a fresh Run on an invalid design and preserve earlier captures.
- Build STEP exchange with external CAD on the local feature base.
  `cad export` writes evaluated CAD, STEP imports, and exact primitives as a named Component or System assembly or one Solid in its local frame.
  Explicit replacement in Solid properties compares local bounds, makes the STEP the new CAD base, and keeps the Solid identity, material, pose, and attachments.
  The desktop change is one Undo action, and saved replacement through `cad replace` uses a revision token and the package save journal.
  Review attachment fit in the containing System after replacing an endpoint.
  Retain named part boundaries and placements in Component and System exports.
  The same command writes binary STL or 3MF for one closed Solid with the selected import frame and millimetre units.
  Qualify manufacturing dimensions in a slicer and measure a physical print.
- Keep persistent rigid attachments between actual Solid endpoints.
  Integrated Components own Solids and movable Joints.
  Composite Components and Systems connect Solid endpoints through Component occurrences.
  Resolve a System's primary body through a Component occurrence.
  Unambiguous placement evidence can propose an attachment.
  Gap and interference checks remain advisory for a valid attachment.
  Expose the same attachment measurements through `cad attachment-fit`, including exact endpoint paths, contacts, and unavailable geometry.
  Measurements use the root System frame in the CLI and the selected occurrence frame in the Workbench overlay.
- Consolidate rigidly attached Solids during physics preparation while keeping authored identity, material-specific colliders, moving Joints, capabilities, and sensor behavior.
  Interactive Runs, authored Scenarios, and headless commands share the same physics preparation.
  Aligned, non-colliding rigid connections with matching damping can share a solver body.
  Keep a solver constraint for valid connections that require separate bodies, including when contact is enabled or damping differs.
  Each Solid retains its own collision surfaces, frame, mass properties, and measurements.
  A Joint's collision opt-out excludes its two authored Solids even when an endpoint shares a solver body with other Solids.
  Dynamic compounds bring their solver island to at least eight iterations per step.
  The world refreshes cached contacts when the relative pose drifts by more than 0.1 mm.
  The torque-impulse actuator uses the effective solver body inertia for the speed and power limits and work accounting.
  Velocity and position servos use implicit feedback against the response of the rigid group to avoid oscillating on a light axis.

### Prior CAD and simulation evidence

The following observations predate the domain cutover and describe the workflows that were exercised at the time.

The Open Cascade comparison, feature-reference and FreeCAD prototypes, exact STEP attachment checks, manufacturing mesh checks, and motor experiments support this direction.
The sketch extrusion workflow rebuilt a flanged adapter when its authored width and thickness changed from 60 and 12 mm to 72 and 16 mm.
FreeCAD measured the resulting envelopes as 60 × 30 × 18 mm and 72 × 30 × 24 mm and confirmed that the mounting bore moved from local X = 12 mm to X = 18 mm.
Studio displayed the rebuilt flange and bore at 100% and ran the adapter in Try.
The production CLI exported the rebuilt part as STEP, STL, and 3MF and rejected disjoint additions, empty cuts, and a self-intersecting profile.
The production CLI exported full and half revolutions about an offset axis and rebuilt the full hub with a Boolean collar and groove.
FreeCAD reopened all three STEP exports as single closed solids and measured the finished hub at 24 × 24 × 14 mm and 3085.044 mm³.
Studio displayed the hub and ran it in Try at 100% on macOS.
The production CLI rebuilt the same 2 mm chamfer after resizing a two-bore plate from 60 × 30 × 12 mm to 72 × 30 × 16 mm and moving one bore after the chamfer in the feature order.
FreeCAD independently reopened both exports, verified the chamfer at the intended −Y upper edge, and measured the expected volumes of 20801.41599 mm³ and 33511.22132 mm³.
The split STEP fixture reported two candidate spans, accepted an explicit choice of the negative-X segment, and the removed-edge fixture blocked a fresh Run.
Studio at 100% showed both bores and the intended chamfer on the resized plate and ran the rebuilt geometry in Try.
The production CLI rebuilt a fillet on the negative-Y upper edge of a dimensioned adapter after the base was resized and the features reordered.
FreeCAD verified the 1.5 mm and 1.8 mm radii, the separate chamfer, and both bores in the two STEP exports.
The CLI reported a split edge as ambiguous, accepted an explicit segment, and blocked a fresh Run when the edge disappeared.
Studio displayed and ran the resized adapter in Try at 100% on macOS.
The CLI checked exported volume and symmetry for paired fillets, paired chamfers, and one chamfer across two explicitly selected segments of a split STEP edge.
An invalid selection blocked the entire export and named the selection to repair.
A Project-owned passive adapter exported as one Solid with a four-edge fillet and a two-edge chamfer.
The containing System preserved the saved attachment to the chassis and ran in both the CLI and Studio Try at 100% on macOS.
In a disposable Project with two simplified motor housings, the same adapter definition served two independently placed occurrences.
The CLI found four contacting attachments with zero gaps or interference, and the passive Run preserved both motor and adapter positions along the chassis.
In a disposable Scenario Basics Project, the cube System kept its identity and delegated its primary body to a new local Device.
The migrated and original Scenes produced identical final poses, and the settling Scenario matched all three assertions at seeds 7 and 11 after updating the Solid reference.
At that checkpoint, the cube, traction examples, terrain, fixtures, sensors, and powered carriage moved into local Devices.
The System entry paths and UIDs were retained, and each new Device received its own UID.
After updating the occurrence addresses, six headless Scenes matched their original body poses, Joint states, sensor reports, and solver body counts before the perception sensor capabilities moved.
The powered carriage kept the same body poses, Joint motion, motor targets, and work at 200, 500, and 2300 steps, spanning the velocity request, position hold, and release.
All 15 saved mounts in Perception Bench and Robot V1 retained their measured fit after the endpoint updates.
At 100% on macOS, Studio showed friction 0.35 for the nested wet lane and fresh D435 depth and RGB frames in Run data.
In a disposable controlled-rover copy, Devices owned the Battery and Computing capabilities, and the original Systems forwarded the supply and execution boundaries.
After updating both the robot and electronics attachment endpoints, the 300-step Run matched the original body poses, Joint states, actuation, and solver body count.
The remaining standalone packages used Device entries with their original UIDs at that checkpoint.
The converted Library packages moved with their assets and Driver workspaces into the Device catalog.
The DDSM115, ESP32, and TT benches, Differential Drive, and Robot V1 keep System-level attachments and routing while their local Devices own the hardware.
The TT flywheel has a separate Device with its existing attachment to the motor shaft.
The CLI validated all 162 example and Library definitions and checked 21 saved attachment measurements against the original assemblies.
Eleven affected Scenarios passed at seeds 7 and 11, covering drives, wheel braking, the flywheel, LED behavior, physical interventions, and arm and gripper motion.
Studio at 100% showed both owned bench Devices and resolved the shaft attachment to the separate flywheel.
The Offline Library opened the relocated blue LED as a read-only Device.
Adding a Box in a Scene created a local Device, and the saved Scene validated and played in Studio at 100%.
The empty System workflow then created and opened a child Device before presenting Solid authoring.
At 100% on macOS, the saved System referenced an owned Device with the new Box and no local Solids.
The migrated Studio attachment-fit fixture retained its gap, contact, interference, and root-frame witnesses.
The Spring carriage retained its System identity and placed both Solids, the linear Joint, the Encoder, and the Battery in a local Device.
After accounting for the new occurrence path, the original and migrated Scenes matched body poses, Joint motion, and solver layout at 1, 3, 300, and 1200 steps.
The existing carriage test verified repeatable measurements at seed 7, different noise at seed 11, and the 4 ms delivery delay.
At 100% on macOS, Studio displayed the settled Joint at 0.04 m and a fresh Encoder reading of 0.0412 m.
The production CLI rebuilt an open enclosure with a thicker wall parameter and exported an open-ended sleeve.
FreeCAD verified 2 mm walls and floor on the original enclosure, 3 mm walls and floor after resizing, and 2 mm walls with no floor on the sleeve.
The resized STEP, STL, and 3MF geometry measured 72 × 40 × 24 mm with 21996 mm³ of material.
Studio showed the open cavity and ran the enclosure in Try at 100% on macOS.
The production CLI verified mirrored additive geometry, signed linear spacing, both full and partial circular patterns, and a bore rotated from vertical into the side of a bracket.
FreeCAD reopened the combined mirror and pattern adapter as one closed solid and verified all eight 4 mm bores at their expected centers.
Studio displayed and ran the adapter in Try at 100% on macOS.
The production CLI used a sketch intersection to trim a 60 × 36 × 12 mm blank to 48 × 24 × 12 mm.
FreeCAD verified both 6 mm diameter, 4 mm deep top recesses and the 4 mm diameter, 3 mm deep bottom recess, including material immediately beyond their floors.
The CLI also qualified through and blind holes from a side face, revolved intersection, and rejection of breakthrough depths and empty intersections.
Studio displayed and ran the trimmed adapter in Try at 100% on macOS.
FreeCAD 1.1.3 reopened a production CLI STEP export with the named plate and pin at their authored placements, including the pin center at (50, 50, 0) mm.
The local pin export was centered at its Solid origin.
FreeCAD also verified the primitive volumes and the exported dimensions and center of an imported part with a nondefault scale and axis mapping.
A bore added in FreeCAD survived reimport into Studio and re-export with the same measured volume of 21109.91154604 mm³.
The reimported plate showed both bores at 100% Workbench scale and ran in Try after choosing convex collision and placing it on Ground.
Explicit replacement of the FreeCAD-edited plate retained its 60 × 30 × 12 mm bounds and used its assigned density to calculate a mass of 57.0 g in the saved CLI workflow.
At 100% in Studio, Undo restored the one-bore version and Redo restored the two-bore version.
Reviewing and saving the manual values preserved the measured 58 g mass.
The review and exact mass field were also checked at the 1280 × 800 minimum content size.
Grouped CLI edits can author named physical materials and set a Solid's manual or calculated mass properties.
Calculated mass uses the same geometry and material preparation as Studio, and unsupported calculations reject the full batch.
The motor-shaft review confirmed the saved calculated result and a live manual override in the Physics Inspector.
Undo restored the calculated values without changing the saved Component.
The saved STEP replacement workflow refused to modify the package while it was open in Studio.
The production macOS CLI stopped an injected worker above its 512 MiB physical-memory threshold and accepted a valid STEP on retry.
The supervisor tests reproduced worker crashes, timeouts, cancellation, memory overruns, and outputs above the file limit and confirmed that Studio reaped the workers.
At 100%, a worker crash during a second STEP replacement left the previous unsaved replacement intact.
After an abrupt shutdown of the disposable Studio process, recovery restored both bores from that draft, and the original XML remained on disk until Save.
PrusaSlicer 2.9.7 on macOS independently opened the production CLI's STL and 3MF exports of the bored adapter.
Both files contained one manifold 60 × 30 × 12 mm part with 220 facets and produced G-code.
The imported STEP axis and scale fixture exported at the expected 10 × 24 × 14 mm.
The imported 48-hole chassis exported as one manifold part with 9,996 facets and dimensions within 0.001 mm of 180 × 120 × 6 mm in the slicer.
On macOS, the opt-in differential-drive Run reduced nine authored Solids to six solver bodies, and the Scenario passed all seven checks in both layouts.
The coaxial fixture matched the manually consolidated reference at 1.000 rad/s under the speed limit and 1.069 rad/s under the power limit, with matching per-step electrical work to the recorded precision in the limited cases.
The full rover with the 3 W actuator limit stayed within the 5.8 mJ motor budget per step after idle power and passed all seven checks in both layouts.
Implicit feedback reduced the standard consolidated rover's left wheel peak from 13.702 to 5.623 rad/s and left motor work from 8.451 to 0.816 J.
Both layouts passed the standard Scenario.
The consolidated rover with a 5.05 rad/s actuator limit passed all seven Scenario checks and neither motor crossed the bound through its own impulse.
The left wheel was at −3.223 rad/s after the impulse and +5.824 rad/s after constraints and contacts were solved during reversal.
Reconstructing work from the applied torque and measured boundary speeds agreed with the recorded energy accounting to within `1e-10 J` at every checked step.
The separate-body rover with that tighter speed limit failed its forward-distance assertion.
The four-wheel Robot V1 consolidated from 18 Solids to six solver bodies, retained fresh RGB and depth samples after ten simulated seconds, and passed its independent motor-routing Scenario.
The guarded-hinge regression preserves rotor contact with a neighboring guard while excluding contact with the housing named by the Joint.
In a diagnostic run, recycled geometry reported 15.7 mm of separation while the support carried nearly the obstacle's 0.85 N weight.
Removing contact recycling entirely stabilized several drop configurations but regressed the egg-grip Scenario.
With the smaller refresh distance and the local solver budget, the obstacle made physical contact above Ground at 600 ms for all five authored drop offsets.
The five offsets also passed in diagnostic copies with a 1 ms step and with the High solver setting at 2 ms.
The egg-grip Scenario retained the egg while lifting the flange past its original height requirement.
The consolidated layout passed all 19 authored Scenarios on macOS, including the full-resolution camera on native Hosts.
At 100% Workbench scale on macOS, the physical-interventions Scenario and the default headless command passed the same five assertions with identical Joint and sensor traces.
The interactive capture reset to zero while paused, and Step then advanced exactly 2 ms.
The runtime occurrence regression covers cloning a compound with a moving Joint and retiring its colliders and Joint on removal or Reset.
Across three warm 10,000-step CLI runs per layout on macOS, median wall time was 1.515 s with separate bodies and 1.522 s with consolidation on the differential-drive rover.
Robot V1 took 1.095 s with separate bodies and 0.982 s with consolidation.
The production STEP supervisor verified the 512 MiB address-space cap, 32 MiB per-file cap, and disabled core dumps in an Ubuntu 26.04 ARM64 VM.
The regression tests checked that the supervisor reaped rejected workers and that a valid job succeeded after limit failures.
Under the production supervisor, the Linux Open Cascade 7.9.2 build passed STEP preparation, millimetre and inch stock evaluation, and the fastener fixtures.
The Linux worker also evaluated a 48-hole chassis under the production limits and matched the macOS Open Cascade 7.9.3 volume to within 0.000001 mm³.
The macOS CLI verified exact face and edge witnesses, a visible blind and through bore, and the opening's coordinates and radius after STEP scale and axis remapping.
The Linux worker returned the same face, edge, and bore coordinates for the staged STEP part under the production limits.
Production viewport geometry selection, Fusion exchange, and a physically measured print still require qualification.
The macOS CLI reported a 0.25 mm STEP gap and a 235.724 mm³ overlap in two saved camera bracket configurations.
The Workbench showed the same overlap at 100% near the minimum window size.
The CLI also identified a 30 mm collider gap, 10 mm collider interference, and a touching pair without changing source.
Cancelling an in-flight STEP measurement reaped the worker and produced no partial report.
A disposable copy with explicit convex colliders ran for five steps and retained the same exact CAD overlap measurement.

## 5. Establish Project and Library ownership

Use `project.xml` to locate the optional owned System, reusable local definitions, Scenes, Scenarios, and exact dependencies.
Local Component and Behavior authoring works without a System.
Mark imported definitions read-only until the user makes an editable copy with a new UID and explicit provenance.
Share one definition across occurrences with independent addresses and settings.
Use contextual Project resource selectors to expose the saved definition index for the active destination.
In Design, select an eligible declared Component and reuse the existing placement, attachment review and Undo transaction to create an occurrence.
Qualify repeated placement from one definition, including independent placement and a single authored definition identity.
Support local external Project references and pinned published System references for Scene participation.
Use the existing save journal and package ownership checks for modifications.

Install a tagged Library snapshot for checkout development.
The v1 distribution direction is complete Git-tagged Library snapshots fetched into a global read-only cache and scanned locally.
Resolve read-only definition UIDs against the Project's exact Library tag and commit.
Read each definition's published version from that snapshot.
A catalog refresh leaves the Project's saved snapshot intact.
Keep publishing a manual maintainer workflow.
Keep authored source, credentials and retained release artifacts independent from reproducible caches.
Resolve composite dependencies through their source closure and validate affected dependencies before changing a Project snapshot.
Keep the remaining publication and release archive details in refinement.

## 6. Establish the CLI foundation

The CLI and authoring operations chapter is approved.
- Deliver essential robotics engineering operations through the single `phoxal-studio` executable using the same domain implementation as Studio.
  Organize commands by authored domain, use the Project's owned System where applicable, and select other definitions explicitly.
  Generate hierarchical help that explains engineering semantics, prerequisites, units, side effects, errors and examples.
  Use ordinary arguments for simple operations and discoverable structured inputs for complex operations.
  Return structured JSON results and actionable diagnostics, consistent exit status, and progress on standard error.
- Resolve the Project from the working directory or an explicit target and reject ambiguous routing independently of the foreground window.
  Use private local IPC to read applied unsaved edits or act through the matching open Studio session.
  With Studio closed, read saved source and require exclusive package write ownership for mutations.
  Reject mutation if the open session cannot be reached.
  Use opaque document-state preconditions to reject stale or conflicting changes.
- Apply single operations and grouped engineering edits atomically, with dry-run validation available before commit.
  An accepted live batch is one Undo transaction, and explicit Project Save persists the live edits.
  An accepted headless batch persists through the package transaction.
  Keep build, execution and other external effects outside authored transactions.
- Expose exact CAD inspection, measurement, sketch and feature authoring, placement, alignment, attachment and validation.
  Return stable geometry references and support temporary modeling references outside the authored dependency graph.
  Expose design-linked settings as explicit bindings to geometry, with effective values and reference validity available for inspection.
- Control interactive Runs through their owning Studio session.
  Let the headless process own each finite simulation or Scenario through completion or cancellation and return its result directly.
  Expose useful progress and cancel owned long-running work.
  Expose hardware discovery, build, verification and inspection.
  Require the same explicit physical actuation authorization as Studio.
- Support capture of the current viewport, independent model rendering, and actual sampled camera frames.
  Independent rendering preserves the engineer's camera and selection.
  Report file locations and capture metadata, and support raw depth with units, intrinsics and validity.

Qualify the CLI with Codex starting from an empty Project and using generated help.
Create an editable mounting bracket, place two occurrences of it, and verify all four rigid attachments.
Reuse a Behavior, bind its settings to geometry, diagnose and retry a Scenario, and export a BOM and printable geometry.
Verify that edits made in the open Project are visible and reversible in Studio.

The current CLI already exposes live and headless inspection, viewport capture, and limited revision-checked mutation.
`project create` and `component create` can seed a blank Project and add locally owned definitions for later engineering edits.
`project pin` adds a definition from an exact installed Library release and returns its alias for reuse.
Grouped `place_library_component` can place the same pinned Component at distinct poses while retaining its Library identity.
A disposable Project pinned and placed an exact Component twice, retained both poses after attachment, and counted one BOM item with quantity two.
`project apply` selects the declared System or an explicit owned definition and routes its batch through the existing authoring transaction.
`--dry-run` validates the same candidate and reports its revision without writing source or adding Undo history.
The grouped input applies batches across existing owned definitions with one revision token per target.
Studio keeps the current view and records the group as one Undo action, and headless apply uses one Project save journal.
A first placement in an empty Design viewport frames the added geometry when its bounds are ready.
The Assembly Browser exposes the first occurrence as soon as it is placed and remembers a manual collapse on subsequent placements. [Native first-placement review](DESIGN_REVIEW_EVIDENCE.md#first-placement-in-the-assembly-browser)
The RS PRO 238-9721 motor rehearsal applied 73 edits across the Component and System in one request, including exact CAD, appearance, and placement. [Native motor rehearsal](DESIGN_REVIEW_EVIDENCE.md#full-motor-authoring-in-one-cli-transaction)
The expanded motor rehearsal applied 106 edits from the same formatted JSON in a closed Project and an open Studio session, with matching candidate revisions and saved XML. [Formatted motor rehearsal](DESIGN_REVIEW_EVIDENCE.md#formatted-cli-cad-batches-in-saved-and-live-projects)
A disposable Project verified that a stale second target rejects the whole batch and that an unchanged Scene can remain open while the edits apply to its sibling definitions.
Studio holds write ownership across its authoring session, and a saved CLI mutation takes the same lock before editing.
An isolated Studio session excluded a saved edit from another state directory until the session closed.
Live `project revisions` and successful grouped `project apply` return the pending save paths and an opaque `save_revision` for that exact set.
`project save --if-revision <save_revision>` persists those applied definitions through the owning Studio session and returns the saved paths and its next token.
A live Scenario Basics Project kept its Scene active while the CLI saved only the reviewed System and Cube Component and cleared their recovery draft.
Changing the pending Component draft invalidated the earlier save token, and a different private Studio registry could not save the open Project.
A clean retry left every source file unchanged and the Run remained stopped.
Native Studio Undo after a CLI Save restored just the latest Cube Component edit, and a second CLI Save listed only that Component while the Scene stayed active.
`behavior settings inspect` returns authored literals and design binding references with measured values or diagnostics.
Typed batch operations can set a literal or bind a Behavior setting and use the same revision and undo transaction as other source edits.
Grouped `attach_behavior` and `connect_ports` reuse a declared local Behavior or an existing exact Library alias and author routes with explicit endpoint paths.
The same group can attach the Behavior, bind its settings to design geometry, and connect its ports.
The CLI can read and author the assembly's internal collision policy through the same source edit as Studio.
A Mobile Collector rehearsal started with a blank Project and applied 87 edits for its pinned Components and Behaviors, rigid attachments, Host, Controller ports and collision policy.
The saved and live edits produced the same System XML, and the complete live batch was one Undo action. [Collector rehearsal](DESIGN_REVIEW_EVIDENCE.md#mobile-collector-assembly-from-a-blank-project)
The CLI-created delivery Scenario passed all ten managed assertions at seeds 1 and 7, and the same Scenario passed in Studio's viewport at seed 7.
The Assembly Browser pins the internal collision policy above the scrolling hierarchy.
Scenario capture identifies the System under test by its authored name or occurrence label, while port addresses keep the same occurrence ID.
A disposable Differential Drive Project reused the shipped Motion package unchanged, connected both wheel inputs, and passed the Rust contract check with a measured 0.07 m wheel radius and 0.46 m track width.
A separate Project resolved its exact installed Behavior alias and rejected a newer release carrying the same definition UID.
Grouped `export_controller_port` exposes an existing System endpoint through an export-only Controller.
The Differential Drive proof restored `drive` through the CLI, reproduced named Scenario failures with a low wheel-speed limit, and recovered all seven assertions at the same seed after correcting that setting.
The Scenario and Behavior Rust files stayed unchanged across the retry.
Grouped `set_scenario_program` links a declared Scenario to an existing local Cargo package and a logical deadline.
A Project created from an empty directory through the CLI attached its cube settling trial and passed three physics assertions at seed 7.
Grouped `connect_scenario_port` links a Rust trial's commands and observations to named public Controller ports.
The Differential Drive trial restored its command and two observation routes through the CLI and passed all seven assertions.
Grouped `set_scenario_scene` points a Scenario to an exact pinned Scene while retaining its subject, Rust program, and logical step override.
A disposable Scenario ran with the pinned v1 Scene after v2 was also installed.
Grouped `set_scenario_subject_placement` edits the owned subject's pose and optional fixed anchor without changing the reusable Scene.
`system ports` compiles the saved System's declared Rust contracts and lists endpoint directions, payloads and simulation mapping availability.
`system validate` lists the declared Computing capabilities using the same System scope as Studio's Host picker.
Grouped `set_system_host` selects one exact Component occurrence and Computing capability for System preparation.
Native Camera selected its Host through the CLI and produced fresh RGB and depth samples plus an active detection indicator in simulation.
A fresh Project reconstructed the Native Camera bench through the CLI from a disposable exact Git Library snapshot of the shipped sources.
Its Scenario linked the pinned optical Scene and observed the compiled Controller ports from the locally owned subject.
Native simulation passed all four assertions at seed 7, including detection, Battery draw, Reserve State and measured obstacle distance.
Headless Run now exports a fresh RGB or depth sample from its final observation with intrinsics, validity, and logical sample timing.
The Native Camera review compared the image and sample metadata with a paused Studio Run at the same tick. [Camera export review](DESIGN_REVIEW_EVIDENCE.md#exporting-sampled-camera-frames-without-studio)
A disposable Differential Drive Project retained its cylinder reference and reported the new wheel radius after a Component edit, and the live socket returned the applied unsaved setting.
`cad inspect` reads an exact Solid address and reports authored CAD history, named values, the owning revision and its initial placement.
Connected inspection resolves the requested owned definition against applied drafts while preserving Studio's active view.
Grouped `project apply` accepts updates to named CAD parameters and adds through or blind holes to signed local faces.
Preview and apply rebuild the exact final geometry of each touched Solid before publishing the group.
A rejected rebuild leaves every target unchanged, including targets that contain only non-geometric edits.
Connected rebuilds run in the background and one Undo action reverts a successful group while preserving unrelated edits made during preparation.
The grouped input can create an editable extrusion in an owned integrated Component and place that Component repeatedly in the same batch.
A disposable Project exported a two-bore bracket at its analytic volume and reported two placements of the same Component in inspection and the BOM.
Grouped rigid attachments use Studio's current-pose frame calculation and record the prepared endpoint geometry.
Grouped edits can set passive Joint mechanics, author a Contact sensor, and map a paired binary contact to an existing Driver's Button output.
The Button Indicator rehearsal rebuilt the plunger Joint, spring, sensor and mapping in one revision-checked transaction.
The saved Scenario passed both seed 1 and seed 7 through managed Linux with the original Rust code and trial inputs. [CLI switch review](DESIGN_REVIEW_EVIDENCE.md#composing-the-button-switch-from-the-cli)
Grouped `align_and_attach_mounts` uses Studio's Mount frame matching to place and attach a moving group in one transaction.
The motor and bored hub rehearsal matched the native result and preserved the shaft Joint in simulation. [Mount alignment evidence](DESIGN_REVIEW_EVIDENCE.md#matching-mounts-from-the-cli)
The grouped CLI editor can detach a rigid connection and install a replacement support in one revision-checked transaction while preserving the original Component placements.
A CLI workflow starting from an empty folder created an all-CAD chassis, editable bracket and motor housing, placed five occurrences, and saved four rigid connections in one batch.
Exact inspection reported contact on all four connections and confirmed the two 6 mm bores.
The workflow exported the bracket as STEP and 3MF, rendered the assembly, and counted two occurrences in the BOM.
The [permanent CLI regression](../studio/tests/cli/bracket_fit.rs) passed in `fd5ddd74` with a nominal 60 × 40 × 8 mm bracket, exact STEP volume and 3MF dimensions.
Changing the shared thickness to 7.75 mm produced two exact 0.25 mm gaps, and 8.25 mm produced two exact 300 mm³ overlaps.
Both changes affected the motor attachments while the two chassis contacts and both motor poses stayed unchanged.
An offscreen session verified that two rigid attachments and their dependent geometry apply together and revert with one Undo while a separate Scene remains open.
`cad measure` uses Studio's surface picker to measure between two exact hits in the assembly frame.
The report preserves both Solid-local witnesses, their placed positions, and the captured root and owner revisions.
`cad pick --kind stock-face` reports the authored Box base and signed side of a uniquely retained nearest CAD face.
The same Component retained `stock/+Z` as the face moved from 6 to 10 mm, and the query rejected split, occluded and removed stock faces.
`cad resolve-stock-face` reevaluates a signed Box face at an explicit tangential anchor.
The worker checks the retained topology and trim, allowing a valid reference under an overhang and returning typed failure for a missing or split face or an anchor on a trim boundary or outside it.
Studio and the grouped CLI persist the Box base feature, signed side, exact tangent coordinates, optional normal offset and Solid-local rotation.
The local frame is prepared from the exact leaf revision before the assembly graph can admit a named attachment.
The saved CLI exercise added a linked Mount, exported it through a Composite, and attached two occurrences without changing their placements.
A thickness change moved the linked pose from 8 to 12 mm, and a passive Scene passed three steps with the exact attachment.
The grouped CLI rejected off-face, changed-base and split-face edits without touching the saved XML.
In a live Studio session, one batch staged a linked Mount, two exports and a rigid attachment without changing saved source.
Dry run, stale revision and invalid anchor left both the active draft and the saved source untouched.
An invalid saved face used by an attachment blocks validation and Run and retains its authored reference for repair.
Native Studio diagnosed a renamed Box base, accepted the explicitly chosen replacement, and showed the saved resolved frame.
One Undo and Save restored the original bytes.
Grouped `move_component` and `align_origins` use Studio's placement planning for direct System occurrences and their attached bodies.
The operations update containing placements while preserving referenced definitions and rigid attachment frames.
The [Workbench guide](WORKBENCH.md#current-cli-workflows) records implemented entry points.
`cad measure` accepts saved external references with an explicit placement in the active definition's frame.
It reports the reference root and owning revisions and reads applied edits in Studio without adding a Project dependency. [Bracket and motor reference review](DESIGN_REVIEW_EVIDENCE.md#cli-measurement-against-a-saved-reference)
`cad plane` uses the same saved reference placement to return a numerical custom Sketch plane in the active definition's frame.
A CLI batch used the reported plane and revision to create the motor adapter Sketch and extrusion in Studio. [Native reference face review](DESIGN_REVIEW_EVIDENCE.md#cli-sketch-plane-from-a-saved-reference)
The remaining edit operations and full workflow qualification are open.

## 7. Deliver the approved Workbench foundation

Implement the [design system](DESIGN_SYSTEM.md) and [Application Shell](WORKBENCH.md) around the same open Project and shared selection.
Keep the current workspace, selection and execution state visible.
The three activities are Design, Develop and Test.
Project management, Library and Settings are global utilities.
The design defaults to the operating system theme on a shared compact neutral palette with inline Undo.
Simulation remains independent from authored edits and hardware control needs an explicit, distinguishable context.
The Project and Library chapter is approved, including the Welcome and Project creation workflows.
The [accepted build, release and Hardware Test direction](WORKBENCH.md#accepted-build-release-and-hardware-test-direction) establishes target-specific Build status and Build Output, managed-environment progress, Create Release in the Project menu, and a distinct hardware readiness workflow in Test.
The [current Develop build workflow](WORKBENCH.md#current-simulation-build-workflows) covers the Virtual, Jetson Orin and Raspberry Pi 2B managed profiles.
The [managed Raspberry Pi 2B build, Run, and Scenario workflows](WORKBENCH.md#current-cli-workflows) are available through the CLI.
The [current Create Release workflow](WORKBENCH.md#current-create-release-workflow) freezes a supported saved Project, selected Simulation artifacts, and available exact Scenario evidence in a named local ZIP.
The CLI can create the same kind of local ZIP from sealed Build and Scenario artifact directories.
The Hardware Test destination connects Studio to the enrolled Host and exposes the bounded development test workflow.
The [accepted fidelity design](WORKBENCH.md#accepted-simulation-fidelity-design) places capability specifications and built-in models in Design, custom simulation Driver and shared operating settings in Develop, and contextual telemetry and sensor views in Test.
Studio distinguishes configured values, modeled estimates, physical measurements and unavailable observations.
The Design Workspace chapter is approved with the requirements for first-class parametric CAD and multi-element alignment.
Chapter 04A establishes the implementation direction for contextual Sketch editing, saved feature history and multi-element alignment.
The Develop Workspace chapter is approved, including the Composition Editor's default graph, searchable connection table, and shared Inspector.
The native System workspace now shows installed Drivers, Behaviors, Controller and typed connections in a graph, with a searchable table and shared Inspector.
Develop exposes Software for graph and build work, and Hardware for logical Host selection, authored resources, cable editing and target-specific hardware compile checks.
Chapter 06 Test Workspace is approved, including distinct Simulation and Hardware destinations, simulation controls below the viewport, capability-driven observation, and current automated test results.
Chapter 07 is approved and supplies [shared interaction patterns](WORKBENCH.md#accepted-shared-interaction-patterns) across the three workspaces.
Use inline property editing, one transaction for a reviewed task, one ordinary modal, one Project Undo history, and stable identity for navigation and actionable diagnostics.
Preserve serializable incomplete Projects and validate engineering completeness and execution readiness at the appropriate operation.
External authoring and live simulation retain independent lifecycle state while Studio and CLI share the same authoring authority.
Chapter 07A clarifies the target presentation for Design scopes, Align and persistent attachment, and Software and Hardware navigation in Develop.
Carry those responsibilities forward as the user proceeds to migration, with the exact controls and labels subject to native qualification.
Qualify design binding creation, reveal, repair and manual conversion through the same workflow.
Keep Hardware Test authorization and verification separate from authored setup, release creation and measured qualification.
Chapter 08 sequences implementation through complete engineering journeys.
Record native review separately from implementation.

## 8. Qualify v1 through engineering workflows

The Testing and Qualification chapter is approved.
Use the [testing policy](TESTING.md) for isolated checks, integration fixtures, repeatable Scenarios, physical evidence and end-to-end acceptance.
Prioritize an end-to-end Design, Develop and simulation workflow for a new robot, with the same authoring operations available through the CLI.
Use existing hardware for the first authorized physical application and purchase robot hardware after engineering readiness.
Manufacture and assemble the robot before the separate physical qualification gate.

### Gate A. Engineering readiness

Design and simulate a complete robot using reusable integrated and composite Components, native parametric CAD, reusable Behaviors and typed connections.
Demonstrate functional camera-based simulation, automated acceptance Scenarios, a bill of materials and manufacturing exports.
Qualify the complete [Codex and CLI engineering journey](#6-establish-the-cli-foundation) from an empty Project.
Demonstrate a basic authorized physical LED application on available hardware.
Use this engineering milestone to inform physical robot hardware purchases.

### Gate B. Physical robot qualification

Manufacture, assemble and verify the robot with its actual motors, encoders, camera and admitted hardware resources.
Exercise the same application logic used in simulation, including controlled failure and recovery, and calibrate Component models where measurements call for it.
Demonstrate autonomous operation under defined physical test conditions.
Record safety and hardware evidence for the actual setup.
Track this gate independently of engineering readiness.

### Next vertical acceptance

In native macOS Studio, **New Project → Robot** created a blank Workshop Indicator Project.
The engineer placed the Button and indicator Component and reused the Indicator Behavior from the same exact installed local Git Library snapshot.
The engineer selected the logical Panel Host in Develop Hardware.
A native Hardware review also displayed an authored physical cable with both endpoints.
The engineer authored both typed Graph routes in Develop Software using checked Rust ports.
A follow-up native review reconnected a route without an additional **Validate**.
In a separate offscreen review starting with neither route, one **Validate** made both ports available for wiring and each pair passed its own compiler check.
The engineer saved the authored System.
The occupied input was refused and a stale live CLI edit was rejected.
A valid grouped CLI rename went through the open Project, and native Undo and Save restored the original System XML byte for byte.
The shipped trial checks light output after press and release with its original assertion thresholds. [Button Indicator example](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/button-indicator/README.md)

Native **Save as Scenario** persisted the Try placement in the owning Project at a fixed 50 mm height with the same subject System UID, source and Library tag.
The Project retained one System.
The attached copy of the shipped Rust trial changed only the occurrence addresses.

A native Realtime free run used the simulated Host and the saved Scenario to exercise a manual plunger press.
The live switch stayed pressed for 68 consecutive readings spanning 8.374 seconds of simulation time.
All 64 light observations inside the steady hold reported emission across all five phases of the 10 ms Driver callback.
After release, the next six sampled switch and light readings were off.
In a separate Fast run, the plunger stayed at full travel across 325.68 simulated seconds and returned after pointer release.
That Fast run had exhausted its modeled Battery, so it qualified the mechanical hold only.

The strengthened Rust trial measures the lowest illuminance at every 2 ms physics step across two complete callback cycles during the settled press.
It reproduced a false dark reading at the exact callback deadline.
After the correction, the native viewport and independent CLI Project both passed at seed 7 with a minimum of 21.60 lx while pressed and 0.00 lx after release.
The strengthened checks completed at 2, 102 and 222 ms.
A separate Battery-backed Driver requested a 20 mW light for 1 ms of a 2 ms step.
It used 20 µJ during that step and zero during the next, with the output off at both observation boundaries.

The [GPIO LED bench](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/hardware-benches/gpio-led-bench/README.md) uses one Blue LED, the reusable Blink Behavior and one GPIO output on the selected logical Host.
Its seed 7 Scenario measured 483.6 lx, 0.0 lx and 483.6 lx across the on, off and on phases.
The same software and wiring compiled for Raspberry Pi ARMv7 and Jetson ARM64.
The bench uses an authored Raspberry Pi target by default, and the Jetson check used a separate Project copy.
Native Develop compiled the applied Raspberry Pi System, marked that result Outdated after a cable edit, and recognized the original source after Undo.
The CLI independently discovered the saved ports, reconnected the same cable ID and resolved the LED Driver requirement to the replacement Host interface.
These checks qualified simulation and compilation for the original fixture.
The supervised [Raspberry Pi LED and button bench](#raspberry-pi-led-and-button-bench-on-december-2) subsequently qualified authenticated staging, activation, button input and a confirmed Stop on the physical Pi.

The native Hardware review used the same Raspberry Pi bench throughout.

- The initial screenshot gave the Host selector most of the form width and rendered cable identifiers and **Edit** as ordinary row text.
  Wiring and available ports now share the main pane, with monospace identifiers, a distinct **Edit** button and a bounded Host inspector showing the operating system and exact Rust target.
- The next desktop screenshot exposed a checkout path in the title, an apparent selection on the first row and crowded Type and Connection columns.
  The title now identifies the Project and active source, the row uses the ordinary table background, and the column headings have room to distinguish the values below them.
- Opening the spare USB host port initially offered an empty selector, and a freshness warning hid a successful constructor check.
  The revised draft disables the unavailable endpoint and identifies the required USB device port.
  Rewiring the GPIO cable marked the previous check **Outdated** and Undo restored the verified result.
- The next draft screenshot showed the recovery message clearly, but the second endpoint sat lower than the first.
  After aligning the fields, the light-theme screenshot at the minimum 1280 × 800 window showed both selectors on the same top edge, with the recovery message and **Cancel** directly below.
  An offscreen regression also checks that the two top edges differ by at most one logical point.
- The final minimum-size screenshot showed the existing cable, four interface rows, the Host and its Raspberry Pi target together.
  **Add cable** was the primary action and **Application constructor checked** appeared directly beneath **Check compilation**, with compiler details available on demand.
  Studio was closed after the review.

Use the same authored Behavior and public contract in the simulation and physical proof.
Record the actual attached equipment and distinguish native target compilation, injected-I/O behavior and measured physical operation.
Continue the camera-based mobile robot alongside that work using the existing CLI fit, export and sampled-camera checks as regression evidence.

The native bracket review started with a chassis and two occurrences of the same gearmotor.
The original naming dialog repeated “Internal Component” in its title and header and prefilled the field with “Component”.
After **Create and open**, leaving via **Done** and undoing the occurrence left the empty Component XML on disk.
The naming dialog now identifies the containing assembly, starts with a focused empty name and explains when placement happens.
In the light-theme review, **Start design** became available after entering a name.
The first draft view showed the chassis and both motors as references, but its **Owned source** label and **Connect your parts** prompt implied the parent was editable.
The context bar now identifies the read-only assembly reference, gives **Finish Component** and **Cancel design** more vertical clearance, and limits connection guidance to the assembly being edited.
At 1280 × 800, the reference name and both actions fit with the Structure panel open.
Canceling an empty design returned to the original System with Undo unavailable.
In a second design, selecting a chassis face and finishing a rectangular sketch produced an editable base extrusion in the CAD Timeline.
**Finish Component** selected the bracket in the System, one Undo removed it, and Redo followed by Save restored it.
The saved source contains the 60 × 30 mm sketch and 12 mm extrusion.
The CLI reported one bracket and two gearmotors, with both original motor placements intact.
For a Component with an authored Solid, Escape in the discard confirmation preserved the sketch and **Discard design** restored the parent without creating a file.
The initial native confirmation clipped its buttons below a short message.
The revised dialog lets the message wrap naturally and gives both actions clearance, with keyboard focus on **Keep editing**.
Studio was closed after verifying the revised dialog.

A separate native review opened a nominal all-CAD fixture with an existing 60 × 40 × 8 mm bracket definition.
The review duplicated the bracket from X = −100 mm to X = +100 mm and authored all four rigid attachments at the existing poses.
Both motor poses stayed unchanged, and Attachment fit reported four exact CAD contacts.
After Save, the native BOM counted two brackets, two motor housings and one chassis.
Editing the shared thickness from the left occurrence to 7.75 mm showed two motor gaps.
Editing it from the right occurrence to 8.25 mm showed two motor overlaps.
Two Undo actions restored the 8 mm thickness and all four exact CAD contacts.
The native Solid export produced STEP and 3MF with the expected 60 × 40 × 8 mm dimensions.
An independent STEP import in CadQuery OCP 7.8.1.1.post1 found one closed Solid at 18,747.610658 mm³ with two 6 mm through bores.
PrusaSlicer 2.9.7 read the 3MF as one manifold part with 428 triangles and sliced it into 40 layers at 0.2 mm each.
The initial screenshots showed repeated **Rigid attachment** labels, truncated endpoint pairs and cramped fit details.
The revised Structure rows show the occurrence names prominently and retain full Solid paths on hover and for accessibility.
The next native review confirmed readable endpoints and exact CAD results, but the report showed only two and a half rows despite available canvas height.
The same review showed a generic four-warning status next to four exact contacts while the report was already open.
In the final native review at 1280 × 800, all four fit rows were visible, and the thickness field displayed the compact value **8 mm**.
Opening CAD Parameters and selecting the saved thickness previously showed **Unsaved changes** and prompted to save on Quit.
After the correction, selecting the same parameter kept the window clean and Studio quit directly.
Unapplied and invalid text still require confirmation.
The reviewer acknowledged all four geometry reviews and saved the assembly, which retained four exact CAD contacts.
A real STEP export displayed the saved filename and success status, and **Full path** disclosed the actual destination.

The combined native workflow began with the chassis and both motors already positioned in a new test Project.
**Design a Component** opened the draft, and **Sketch** started an empty sketch against those references.
The sketch projected a construction line from the two motor faces and defined a 60 × 40 mm rectangle with two 6 mm circular cutouts.
Studio previewed the 8 mm extrusion and saved the first occurrence through **Finish Component**.
**Duplicate** reused the same definition, and **Position & Rotation** placed the second occurrence 200 mm from the first.
All four rigid attachments were authored with **Attach at current positions…**.
The saved chassis and motor positions and rotations matched the original source.
Studio and the CLI reported four CAD contacts across the distinct chassis and motor pairs, and the CLI BOM counted two uses of the same bracket definition.
Setting thickness to 7.75 mm from the left occurrence showed a 0.250 mm CAD gap at each motor.
Setting thickness to 8.25 mm from the right occurrence showed exactly 300 mm³ of CAD interference at each motor.
The two chassis contacts persisted in both cases.
Two Undo actions restored the saved 8 mm source and all four CAD contacts.
CadQuery OCP 7.8.1.1.post1 independently reopened the native STEP as one valid 60 × 40 × 8 mm Solid with two 6 mm through bores and a volume of 18,747.610658 mm³.
PrusaSlicer 2.9.7 loaded the native 3MF as one closed 428-triangle part and generated 40 layers at 0.2 mm.
Physical printing and dimensional measurement remain open.

The native attachment preview initially tinted the previously selected occurrence while reviewing a different pair.
It now highlights the two Solid endpoints and identifies the collision-shape check in the review text.
At 1280 × 800, the Sketch Palette initially required a second scroll after adding a cutout near the bottom of the panel.
**Add Cutout** now brings the new shape, center and diameter fields into view.
The compact native review verified direct diameter entry after the automatic scroll and cancellation without saving the draft.
Studio was closed after the review.

#### Integrated Component Joint authoring on 2026-12-01

The grouped CLI operation `add_joint_at_current_pose` creates fixed, rotational and linear Joints between local Solids.
It uses the same Component-local frame construction as native Studio, with the existing authored positions as zero travel.
A Project group can define the two CAD Solids and then use their local IDs to create the Joint.
The [CLI example](WORKBENCH.md#current-cli-workflows) specifies a Component-local anchor, direction and rotational limits.
A fresh closed Project accepted one dry-run and apply group that built both extrusions, created the Joint and placed the Component in its System.
The saved System then passed `system validate`.

The native light-theme review at 1440 × 900 showed that opening the original Joint editor cropped the moving Solid and called the anchor and axis System coordinates.
The editor now frames both Solids on entry, labels the reference and connected Solids, highlights the chosen Component axis and uses a **Create Joint** action.
At 1280 × 800, both Solids, their roles and the anchor marker remained visible in the docked review.
At 1024 × 640, the original one-item Joint menu and duplicate framing action took space from the creation flow.
The toolbar now enters surface picking directly, and the viewport toolbar provides **Frame both Solids**.
The compact review shows the two Solid names, Joint type and placement choices together, with the primary action fixed while the axis and precision fields scroll.
The reviewer created a rotational Joint on the two CAD Solids and restored the unconnected state with one Undo.

In the open Project, a CLI dry run rejected a missing endpoint without changing the saved Component.
The valid dry run and apply returned the same candidate revision.
Studio showed the newly created Joint with a zero initial angle and travel from −45° to 90°.
The reviewer saved the Component from Studio and closed the application.

#### Joint travel and actuation on 2026-12-01

`set_joint_travel` and `set_joint_actuation` configure an existing Integrated Component Joint through the same revision-checked Project edit.
Travel edits leave the Solid poses and Joint reference frames at their authored zero coordinates.
The Project preview checks affected occurrences for conflicting attachment frames, cycles and incompatible travel overrides.
The motor operation configures limits, power, optional transmission response and optional closed-loop control.
Enabling or disabling the model edits the definition used in simulation.

At 1440 × 900 the original Joint editor cropped one Solid and let a 105° value reach **Apply** even though travel ended at 90°.
The updated editor frames both endpoints, uses the same reference and connected roles as Joint creation, and shows the travel error beside the angle before the user can apply it.
Correcting the entry restored the live preview and enabled **Apply**.
At 1280 × 800 the CLI-configured CAD hinge showed both endpoints at its new 30° pose, travel from −40° to 80°, and an enabled motor capability.
Opening the original Actuation disclosure could leave the first numeric value below the scroll area.
The compact editor gives the fields more room and scrolls the Actuation section into view when opened from the Structure row or the disclosure.
At 1024 × 640 the reviewer changed the torque from 4 to 5 N m with **Apply** visible, then used Undo and reopened the section to confirm it was back at 4 N m.
Studio was closed after review.

The CLI accepted the same candidate revision in dry-run and live apply, and Studio saved the changes.
The grouped regression also rejects a travel change that would break an attachment between two reused occurrences, while preserving the original Component and System files.

#### STEP import and extension on 2026-12-01

The Solid toolbar now exposes **Import** directly, and the original **Primitive** menu contains the three basic shapes.
At 1440 × 900 the original import command was hidden under **Primitive**, and the first supplier plate appeared near the origin at an unreadable scale.
The first import now frames the actual geometry and presents its file name beside **Place** and **Cancel**.
Cancel returned to the empty Component without creating a source record or asset.
At 1024 × 640 the preview and both actions stayed visible.
Placing the first plate originally covered it with transform handles.
The 1280 × 800 review confirmed placement now enters **Select only**, shows the STEP base in the Timeline, and leaves the original bore clear in the viewport.
Undo removed the newly placed Solid in one action.

The compact native workflow imported a 90 × 44 × 8 mm supplier plate, picked its top face and added a 6 mm through hole through an exact preview.
Undo preserved the imported STEP base, and Redo restored the machining feature before Save.
The package-owned STEP matched the supplier file byte for byte.
The saved result exported to STEP and 3MF.
CadQuery OCP reopened the STEP as one valid closed Solid with the original 8 mm and new 6 mm bores and measured a volume of 31,051.681469 mm³.
An independent triangle-topology check found one closed oriented 3MF shell with both through holes and the same outer dimensions.
PrusaSlicer 2.9.7 loaded the 3MF as one manifold part and generated G-code.
Studio was closed after review.

`cad import` now previews and saves the initial STEP base of a new local Solid.
The review token binds the definition revision, new Solid identity and placement, and immutable STEP bytes.
The CLI admits the XML and asset in the ordinary package save journal and refuses to write while Studio owns the Project.
The exact regression imports supplier geometry, reuses the same asset bytes for a second Solid, extends the first with Hole, and verifies the re-exported volume.
The same reviewed CLI import admits GLB meshes as file-backed Solids with explicit unit scale and source axes.
Studio and the CLI derive the same immutable package reference from the imported bytes.
An explicit mass, centre and inertia can be reviewed and saved when a supplier mesh has no closed volume.
Optional GLB clearcoat uses the original core material, while required extensions outside the supported set still produce an import error.

#### Sketch dimensions and L-bracket on 2026-12-01

The desktop baseline began with an empty Component and a six-line closed contour drawn in the sketch viewport.
**Dimension** originally exposed the selected segment's start coordinates without a direct length input.
The toolbar now focuses **Line length** in the Sketch Palette, and a compact readout beside the blue selected segment shows the same rounded measurement.
The Light desktop review corrected inconsistent precision and replaced the generic invalid-number message with the actual permitted range.
Entering zero kept the geometry intact and disabled **Finish Sketch**, and Escape restored the valid entry.

At 1024 × 640 the saved sketch could be reopened by double-click or Enter, but its selected toolbar still offered a blank Sketch.
The Solid toolbar now shows **Edit Sketch** on selection, with **Add to Sketches** in Structure available to create another.
The compact sketch previously showed the saved Solid behind the edited outline without explaining when it would change.
The palette now states that linked Solids rebuild when editing finishes.
The Light review at 1280 × 800 and 1024 × 640 checked the focused input, visible readout, sketch context, and completion actions.

The native workflow drew the L-bracket, set its lower edge to 70 mm, constrained the lower and right edges, and extruded the closed profile to 18 mm.
Reopening the Sketch and changing the lower edge to 75 mm moved the linked right edge, preserved both constraints, and rebuilt the same extrusion.
Undo and Redo restored the Sketch and linked Solid together, and Save preserved the new measurement after reopening.
CadQuery OCP measured STEP widths of 70 mm and 75 mm and confirmed unchanged height and depth, with one valid closed Solid in each file.
The 3MF exports matched those extents, and PrusaSlicer 2.9.7 recognized the updated 3MF as a single manifold part and generated G-code.
Studio was closed after review.

#### Two-direction chassis pattern on 2026-12-01

The native workflow started with an empty Component, drew and dimensioned a 180 × 120 mm rectangle, extruded it to 6 mm, and placed one 6 mm through hole on the top face.
The first Pattern review at 1440 × 900 offered a single direction, and the engineer would have had to create separate seed holes and rows to cover the chassis.
**Second direction** now exposes two orthogonal Solid-local axes with separate counts and signed spacings.
An exact preview shows the entire grid before one **Add Pattern** writes it to the Timeline.

The initial 1024 × 640 layout put the second spacing below a short scrolling area after a failed build.
The final layout aligns the two rows of axis, count, and spacing controls and puts the total beside the toggle.
The diagnostic identifies the row and position, with details in the scrolling area and **Cancel** and **Preview Pattern** fully visible.
The native check rejected an 8 × 9 count above the 64-position limit, then rejected a spacing that projected holes outside the plate.
Correcting the spacing restored the exact preview without scrolling.

At 1024 × 640 Studio created 48 holes in an 8 × 6 grid with 20 mm and 14 mm spacings.
Undo removed all 47 copies together and Redo restored the grid.
At 1280 × 800 the **Grid pattern** Timeline step exposed both spacings and rebuilt the same feature after changing the second spacing to 12 mm.
Save and reopen preserved the changed spacing, and suppression left the original hole available by itself.
Studio was closed after review.

An independent CadQuery OCP check reopened both STEP exports as one valid closed Solid, verified all 48 through holes at their expected centers and 6 mm diameter, and measured the unchanged 180 × 120 × 6 mm extents and volume of 121,456.991842 mm³.
Both 3MF exports were single closed oriented meshes with the same extents.
PrusaSlicer 2.9.7 recognized the updated 3MF as one manifold part and generated G-code.
The grouped CLI accepts the same optional second direction, preserves two named spacing expressions, and rejects repeated axes, excess total positions, zero spacing, and a geometrically invalid row before writing source.

#### Scenario environment and placement on 2026-12-01

In Studio's **Scenario Basics** Project, the Scene switch was behind an unlabeled icon and the Library chooser used an empty filter column.
**Change Scene** now sits beside the environment name and authority in Structure.
The focused **Choose Scene** dialog shows the target Scenario, exact Library release, physics step, ground, placements, and frames before **Link Scene**.
The dialog explains when linking adds a Project dependency and when the Scenario needs saving.

The Light desktop review checked the chooser at 1440 × 900 and 1024 × 640.
Cancel kept both source files intact.
The linked Scene opened read-only and returned to the Scenario through the same navigation.
The compact placement dialog now shows the full Position and Rotation rows, and the result's Structure shows the Scene name from the capture.

Studio saved and reopened the same `cube` occurrence with an initial Z of 450 mm using `Drop Test Bay` from Library `v1.0.0` after a newer `v2.0.0` was installed.
The original System, local Scene, test program, and pinned Library Scene retained their source bytes.
Studio and the CLI both passed all three simulation checks at 600 ms with seed 7.
The report's Scene digest matched the exact cached `v1.0.0` definition and its 2 ms step.
Studio was closed after review.

#### Save as Scenario and Battery Driver logs on 2026-12-01

The original **Save as Scenario** review led with technical file counts.
The dialog identifies the simulation preview and explains the System source, the saved initial placement, and the separate Scene before showing the destination.
The desktop review checked the two dialog stages, a wrapped destination path and all footer actions between 1440 × 900 and 1024 × 640.
The standalone workflow saved a custom folder and a new local System with its own UID.

At 1280 × 800, **Place on Ground** followed by **Save as Scenario** originally returned a private temporary path and rejected publication.
The copy planner now checks the applied documents against the live preview and uses the saved source bytes to detect external changes during publication.
The repeated native workflow saved the 100 mm initial Z, registered one Scenario in the existing Project and used the original System UID and source.
Both native workflows kept the original System and Component source bytes.
A regression checks that an external Scene participant changed after review still prevents publication.

In **Controlled Rover**, the Battery's Driver logs showed both powered wheel occurrences.
The original loss notice wrapped and used internal terminology about history limits.
The updated panel states how many older messages were discarded and how many retained messages are shown.
The native filter isolated `rover/left` and showed the matching and retained totals while the Run stayed paused.
Studio was closed after review.

#### Arc radius and rounded bracket on 2026-12-01

At 1440 × 900 the selected circular arc exposed only the start and through point coordinates through **Dimension**.
The command now focuses **Arc radius** in the Sketch Palette and shows the measured radius beside the selected curve.
At 1024 × 640 the focused field, curve readout and **Finish Sketch** all stayed in view.
Entering 15 mm showed the 20 mm minimum beside the field and preserved the last valid curve until the engineer entered 25 mm.
At 1280 × 800 the reopened document showed the saved 25 mm value, and selecting a straight segment switched back to **Line length**.

The native workflow rebuilt the same 12 mm extrusion and preserved both arc endpoints and the other contour segments.
Undo and Redo restored the Sketch and its linked Solid together.
The saved STEP reopened in CadQuery OCP as one valid closed Solid with one cylindrical face of radius 25 mm, 40 × 35 × 12 mm extents and a volume of 15,354.714 mm³.
The 3MF contained one closed oriented mesh with the same nominal extents.
PrusaSlicer 2.9.7 recognized one manifold part and generated G-code.
Studio was closed after review.

#### Direct sketch selection and removal on 2026-12-01

In the original native workflow, Backspace left a selected independent circle intact, and **Remove Profile** sat below the dimensions in the Sketch Palette.
The palette now puts the whole-item action immediately below the selector and explains why a profile referenced by a CAD feature is protected.
Delete and Backspace act on unambiguous viewport picks, and clicking empty canvas clears the selection.
Use **Trim** to remove a span bounded by intersections in a contour or path.

At 1024 × 640 in Light appearance, the selected independent circle disappeared with Backspace, and the linked two-hole rectangle, construction line and extrusion remained.
**Finish Sketch**, Undo, Redo and Save applied and restored the removal as one change, and the saved source differed only by removal of the circle.
At 1280 × 800 in Dark appearance, reopening preserved the edit, and **Remove Line** remained reachable without scrolling.
**Cancel Sketch** restored the test removal of that construction line, and Studio closed after review.

#### Selected Sketch segments on 2026-12-01

In Dark appearance at 1440 × 900, Sketch highlighted the middle arc of an open path but originally directed Backspace to Trim.
The Sketch Palette now places **Remove Segment** beside **Remove Path** and distinguishes **Open at Segment** from **Merge at Start** on closed contours.
At 1024 × 640 in Light appearance, the selected edge and both actions remained legible, with **Finish Sketch** visible.
Selecting an arc junction gave guidance to pick the curve away from its control points.
Backspace removed the middle arc and left both adjacent paths in place.
The selection cleared after removal, and a second Backspace left both paths intact.
**Open at Segment** removed the selected contour edge and preserved the two lines and arc that remained.

**Finish Sketch**, Undo and Redo applied and restored both removals together.
The saved XML retained the original endpoints of the remaining paths and the exact through point of the remaining arc.
Reopening at 1280 × 800 in Dark appearance showed all three open paths in the viewport and Structure.
All 26 sketch tests passed, including the cases for preserved expressions, linked profile protection and path capacity.
Studio was closed after review.

#### Plane alignment and bracket fit on 2026-12-01

At 1440 × 900 the original command required two moving parts, acquired their points in selection order, and hid the selected points before confirmation.
At 1280 × 800 one selected bracket opened the command, picking its own face as the fixed plane showed corrective guidance, and cancelling left the source byte for byte unchanged.
At 1024 × 640 the original floating review obscured a bracket and clipped **Offset**.
The docked review showed the offset, movement and confirmation beside the model, with the fixed-plane label moved clear of the two surface markers.
**Frame all parts** made the assembly selectable during picking, and the viewport fitted the referenced parts again when the review opened.
Opening the review in a native window and docking it again preserved the offset, the geometry preview and both signed movements.

The native workflow accepted the two bracket points in either order and previewed movements of −15 mm and −25 mm at an 8 mm offset from the upper chassis face.
Apply, Undo, Redo and Save moved both brackets to their intended height while preserving their rotations and the exact fixed chassis and motor placements.
A separate grouped CLI edit then attached the brackets to the chassis and the motors to the brackets at the solved poses.
Exact CAD verification found all four contacts, with zero gaps or interference.
Studio was closed after review.

#### Exact plane alignment from the CLI on 2026-12-01

The grouped edit schema exposes `align_to_plane` with Solid-local rays, a signed offset, and optional checks for the reviewed owner revision and STEP input digest.
It resolves the exact references on the staged geometry, moves the same authored groups as Studio, and passes the resulting poses to attachments in the batch.
The geometry worker prepares the references in the background when Studio owns the Project.

The saved CLI regression created the chassis, bracket and motor geometry, aligned both loose bracket occurrences, and authored all four attachments in one batch.
The dry run and apply returned the same candidate revisions, and exact CAD verification found four contacts with zero gaps or interference.
A missing ray hit, stale owner revision, duplicate moving reference and stale STEP digest each rejected the transaction before writing source.
A separate Component edit aligned one STEP-based Solid against another and preserved their source asset and rotations.
Repeating that alignment at the resulting placement reported no change.

At 1440 × 900, the live CLI edit moved both brackets in the open viewport without changing its framing or writing the saved XML.
One Undo cleared the draft and one Redo restored both positions.
Studio Save reproduced the earlier native alignment within 10⁻¹² m while preserving the chassis and both motor placements.
Studio was closed after review.

#### Clearance before attachment on 2026-12-01

The original **Measure** command opened point picking, and **Attachment fit** inspected only authored attachments.
The Design toolbar now distinguishes **Point Distance** and **Clearance** with separate symbols and actions.
Clearance takes two visible Solids, keeps the selected pair visible, and uses the same Open Cascade query as exact attachment-fit inspection.
At 1024 × 640 the full pair fit on its own row, overlap was shown to three decimal places, and **Reset** and **Done** remained beside the result.
The connection suggestion stays out of the viewport while either measurement tool is active.

At 1280 × 800 macOS Studio measured 15 mm from the chassis to the elevated bracket and reported contact on the other bracket.
A second pick on the original Solid kept the first reference and showed how to continue.
Moving the contacting bracket 4 mm into the chassis from the live CLI cleared the old result in Studio and reported 9,373.805 mm³ of overlap on reselecting the pair.
The exact result matched the intersecting thickness multiplied by the area of the bracket with both bores removed.
The same CLI command reported the unsaved placement's root revision while the System XML stayed unchanged.
Undo restored the original placement, the point-to-point measurement remained available, and Studio was closed after review.
The CLI regression measured a rotated-box gap, detected contact between a primitive and a CAD Solid, and checked partial overlap and complete containment against analytic volumes.
The existing attachment-fit regression still measures the 20 µm gap on the imported STEP camera compound with separate screws.

#### Captured Driver diagnostics on 2026-12-01

Driver logs were below the assertion list and gave no direct route to their authored occurrence.
**Test results** now offers **Checks** and **Driver logs** beside each other when a case captures Driver messages.
The occurrence, search and severity controls fit on one row with **Open Driver in Develop**.
At 1024 × 640 the first message was visible in the default drawer, and the occurrence menu opened above the controls with both wheel paths visible.
The results strip presents the failed check count in a single phrase.

A disposable **Controlled Rover** fixture at seed 7 finished at 1.702 s with one deliberately failing check and 34 captured warnings.
Choosing the right wheel narrowed the list to its 17 messages and opened **Drive · Driver · Rover / right** despite both wheels using the same Driver definition.
Returning to **Test** restored the original capture, filter and framing.
Studio was closed after review.

#### Theme-aware simulation ground on 2026-12-01

In light-theme Test setup at 1440 × 900 the near-black built-in ground hid the Rover's wheels and made the viewport look dark.
The built-in ground now uses a neutral finish from the same presentation palette as the sky and fog.
The revised setup still showed the grid, both wheels and the ground shadow.
Switching to Design showed its usual light sky and model grid without the simulation ground.
The completed seed 7 capture kept the neutral floor, visible wheel edges, contact shadow and readable results at 1280 × 800 and 1024 × 640.
Studio was closed after review.

An independent live viewport capture included the light ground and its shadow.
The matching isolated capture showed the same Rover against the sky alone.
A saved offscreen render showed the dark palette's neutral ground and the same contact shadow.
The same point on the Rover chassis sampled sRGB (104, 128, 140) in all three images.
The presentation follows the displayed world's ground flag while preserving its source, lighting and execution settings.

### Execution order

The implementation sequence follows technical dependencies and the [architecture acceptance milestones](PHOXAL_V1_ARCHITECTURE.md#15-acceptance-gates-and-milestone-ordering).
Core implementation, the accepted UX/UI design and qualification through actual Studio and CLI use advance together.
- Continue [domain ownership](#1-consolidate-domain-ownership) and [typed composition](#3-qualify-sdk-reuse-and-simulation-fundamentals) through complete robot trials.
  Build, Play and Test now use the managed Linux environment selected from the authored Host. [Managed execution review](DESIGN_REVIEW_EVIDENCE.md#managed-execution-from-build-play-and-test)
  The physical Raspberry Pi bench qualified the LED and button lifecycle, including a confirmed Stop. [Supervised Raspberry Pi review](#raspberry-pi-led-and-button-bench-on-december-2)
- Advance [CAD and composite authoring](#4-build-the-cad-and-mechanical-foundation), [Library and BOM](#5-establish-project-and-library-ownership), [CLI](#6-establish-the-cli-foundation) and [native UX](#7-deliver-the-approved-workbench-foundation) in parallel once they share the needed ownership and measurement interfaces.
  Keep the end-to-end bracket workflow as a regression and continue the other P4 CAD parts and composite assembly acceptance checks.
  Use the [Twin articulated arms Project](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/twin-arm/README.md) and its grouped CLI reconstruction as the M2 baseline for reusable composites.
  Retain the native placement, named attachments and independent shoulder simulation as the corresponding M2 regression workflow.
- Join reusable mobile motion, force and energy checks, delivered RGB/depth, and articulated manipulation into progressively complete System trials.
  The existing Differential Drive, camera and Vacuum proofs cover individual boundaries.
  Use the joined workflows in the representative street-cleaning Project before Gate A, and measure the actual prototype under Gate B.
- Extend the existing named ZIP to preserve the complete dependency and physical artifact closure.
  Use the early LED workflow to qualify packaging where possible and retain the final supported artifacts and their exact evidence after Gate B.

Apply Chapter 8's native workflow and visual qualification criteria at each milestone.
Its controlled collection trial is an intermediate proof within the approved street-cleaning journey.
Use the approved CAD scope and Open Cascade worker, and exercise the desktop and 1024 × 640 compact layouts specified by the [testing policy](TESTING.md).

## Remaining implementation and qualification

1. Qualify target profiles, managed OS images and native dependencies for the supported physical applications, and verify that their release archives contain the resolved dependencies and exact tested artifacts.
2. Exercise authenticated enrollment, resource binding, artifact transfer, explicit start and stop, live interaction and recovery on the remaining physical setups.
   Qualify discovery from the downloaded macOS package with its Local Network permission.
3. Numerical capability models, actual hardware measurements, and physics qualification limits under the settled fidelity architecture.
4. Complete editable System templates, SDK and Library compatibility, and Git-based publishing.
   Accepted decisions and design-linked settings are tracked below.
5. Complete the [CLI rollout and acceptance](#6-establish-the-cli-foundation).
6. Set measured tolerances, representative performance budgets and hardware procedures under the approved qualification approach.
7. Qualify the approved Test and shared interaction workflows in native Studio using Chapter 8's migration sequence.

Prior evidence applies to the recorded source and setup.
The current migration requires its own qualification before it can supersede that evidence.

### Repository separation and alpha releases

Follow the [repository and versioning decisions](ARCHITECTURE.md#repository-ownership) for `phoxal/phoxal`, Studio, Library and Examples.
The [standalone Phoxal SDK](https://github.com/phoxal/phoxal) contains the portable SDK and procedural macros at `1.0.0-alpha.1`.
A disposable external Cargo project reported the same SDK source revision from the checkout and from independently unpacked SDK and macros archives.
Changing only the macros source changed the combined revision.
A fresh Cargo project built both packages from one exact public Git revision and exercised a re-exported macro.
Studio now builds against the exact standalone SDK revision recorded in `Cargo.lock`.
The macOS bundle embeds the SDK workspace for offline preparation, and the old monorepo SDK source has been removed.
Scenario Basics passed under the packaged CLI and in the native viewport using the embedded SDK. [Bundle and Scenario review](DESIGN_REVIEW_EVIDENCE.md#bundled-sdk-and-scenario-results)
A Button Indicator release includes the SDK workspace and reruns offline from extraction when the receiving application has no SDK resource.
The first [public Library snapshot](https://github.com/phoxal/library/releases/tag/v0.1.0) is `v0.1.0` at `dc0f17f4ce0c8931cc29aa67d5244161389ddfd1`.
MIT covers the original Phoxal code, models and documentation, and the snapshot retains the identified third-party terms.
Studio fetched the approved public snapshot into an empty cache, and the extracted alpha app opened its bundled catalog without an installed Library.
The native Library created and opened an editable Phoxal Robot V1 Project with all five declared Scenarios and the exact offline Library sources.
The macOS packaging script now fetches the Library by tag and commit, and Studio can use the bundle to resolve the exact pin with an empty user cache.
A Studio-only checkout built and packaged the candidate without an adjacent Library or Examples checkout. [Bundled Library review](DESIGN_REVIEW_EVIDENCE.md#bundled-library-from-a-standalone-studio-checkout)
The macOS bundle now builds and includes the CAD worker and its Open Cascade libraries from verified source inputs.
The [Studio alpha release workflow](DISTRIBUTION.md) verifies the ad hoc signed bundle before and after archive extraction, preserves the signed launcher’s tool receipt, and stages the ZIP as a GitHub release draft for native qualification.
The first public download requires a successful manual first launch, CAD export and managed Scenario from the draft archive.
The local package built from the `v1.0.0-alpha.1` tag verified its signature, offline catalog and CAD export after extraction, and the Controlled Rover Scenario passed three checks at seed 7.
The tagged Studio workspace suite passed 1,044 tests on Apple silicon using the exact public Library and Examples revisions selected by CI.
The hosted `v1.0.0-alpha.1` build failed on Xcode 16.4 because the synthesized async socket API attempted to transfer a non-Sendable Virtualization connection.
The early launcher check added for `v1.0.0-alpha.2` also found that Xcode 16.4 attempted to transfer the virtual machine when starting or stopping it.
Studio `v1.0.0-alpha.3` uses the framework's completion handlers to keep the socket connection and VM lifecycle on the virtual machine's main queue.
The macOS 15 GitHub runner compiled the updated launcher with warnings denied in both workflows.
On macOS 26.6.2 on Apple silicon, the extracted local `v1.0.0-alpha.3` archive passed its ZIP checksum, app signature, VM tool receipt, offline Library lookup and exact STEP export checks.
It validated all 30 public Examples Projects from the bundled Library and passed the Controlled Rover Scenario at seed 7 after setting up the managed environment in an empty Studio state directory.
The same archive passed all 16 assertions across five Robot V1 Scenarios at seed 7 using Library `v0.1.0` and managed Linux.
The cases measured drive distance from both encoders and chassis motion, verified a depth-guided stop with a live drive request, compared forward camera coverage for three motion requests and verified that narrow and partially visible obstacles kept the rover stopped.
The ZIP from the hosted `v1.0.0-alpha.3` draft passed its SHA-256, app signature, pinned Library and exact STEP checks after download and extraction.
It also validated all 30 public Examples Projects and passed all three Controlled Rover assertions at seed 7 after preparing managed Linux in an empty state directory.
The draft awaits the browser-downloaded macOS first-launch check before publication.
The standalone Cargo boundary audit also passed for Studio packages and the resolved SDK.
The Library's hosted file-type and asset-checksum checks passed for the public tag.
The [public Examples repository](https://github.com/phoxal/examples) contains 30 schema 1 Projects, including separate Projects for variants with different owned Systems.
All 30 Projects validated with the public Library fetched into a fresh cache and again with only the Library bundled in the local alpha archive.
Retire legacy repositories after qualifying the public replacement and auditing their consumers.
The migrated sources preserve all 144 authored definition UIDs.
Each Library Component, System or Behavior resolves through an alias on the exact Project pin.
Studio resolves official Library Cargo dependencies from the same snapshot while preparing the managed application or capturing a release.
Project releases carry upstream license files and Library asset provenance alongside the selected geometry.
The UR5e workcell release used a passing Scenario at seed 7 and carried all seven link meshes, the upstream BSD license and mesh provenance.
The extracted Project validated using its packaged Library snapshot and an empty shared Library cache.
The Examples workflow verifies the selected Apple silicon Studio archive's checksum, app signature and version before using its bundled Library to validate the saved Projects.
Run managed Scenarios on a suitable physical Mac to qualify execution as well.

### Studio website

The [Studio website repository](https://github.com/phoxal/studio-website) serves the V1 Alpha introduction and download page through GitHub Pages.
The deployment passed and both pages were reviewed at desktop and mobile widths.
GitHub Pages validated DNS for `studio.phoxal.com`.
The custom domain still needs an approved HTTPS certificate.
The shortened Phoxal homepage is prepared and will link to the Studio domain after it works over HTTPS.
The Studio site uses Phoxal's graphite and teal identity.
The homepage shows six [full-window captures](https://github.com/phoxal/studio-website/tree/main/assets/screenshots) from the tagged alpha and links to the public Library, Examples and Rust SDK.
The site shows how Studio helps developers validate designs before building, reuse hardware and software, develop in Rust, and run repeatable tests.
Claims about hardware model validation require evidence for the specific model.
The static HTML, CSS and minimal JavaScript read release metadata generated by GitHub Actions from GitHub Releases.
The downloads page shows a pending release when no eligible archive is published.
The flagship robot demonstration and analytics are deferred.

### Library, dependencies and reuse

The November 29 refinement settled Components, Behaviors, Systems and Scenes as Library categories.
A System owns its Scenarios and Controller.
A published System can include its Scenarios with the Project, and a reusable Scene can serve multiple independent Systems.
Resolve published definition UIDs against the Project's one pinned Git snapshot.
Keep individual definition versions and recoverable immutable snapshots so that later tooling can migrate to individual pins.
Download snapshots separately from an explicit Project update.
Validate the complete affected dependency closure before applying an update.
Resolve constituent Components automatically while retaining one definition identity across independently placed occurrences.
An editable local customization receives a new UID and carries its source provenance.
An editable composite retains references to its original constituent definitions until the engineer customizes a specific constituent.
Studio's **Create Editable Copy** and the closed-Project `component copy --library-alias` command use the same copy transaction and preserve the exact Library links.
An editable Project can start from a published System and copy its manifest-declared Scenarios that target that System.
Local Scenes and Scenario programs travel with the copy, and an independent Library Scene remains an exact dependency.
Shared local Scene source is copied once, with new identities for the copied definitions and preserved subjects and occurrence addresses.
Scenarios that declare the same local Rust package retain one editable copy of that package.
A global-cache Library update preserves the existing pin during review and writes the new pin only on Apply.
Portable Projects with bundled sources require the pin and bundled sources to be updated together.
See the [Library snapshot and Project copy review](DESIGN_REVIEW_EVIDENCE.md#installed-library-snapshot-and-project-copy).
Derive the bill of materials from the System, expanding composite Components and counting each occurrence of an integrated Component as a complete item.
The bill of materials covers quantities and available manufacturing or product metadata, and excludes prices and purchasing.
V1 supports explicit links from typed Behavior and Controller settings to named physical design parameters and a small set of selected assembly measurements.
Connection-based inference is deferred, and manual values remain available for effective dimensions measured or calibrated outside the model.
Preparation resolves explicit selections to ordinary Rust constructor values from the captured design.
The reusable Behavior runs with typed values and has no dependency on CAD or the Project hierarchy.
The geared Differential Drive System uses the modeled left wheel radius and initial distance between wheel origins for the same Motion and Odometry packages.
The hub System now takes its radius and track width from the named tread cylinders on the two modeled hub wheels.
Both portable Scenarios passed with unchanged Behavior code.
A disposable wider assembly resolved a 0.52 m track in both Behaviors, and a named 80 mm CAD radius changed the commanded motion as expected.
The software check rejected a missing Solid and a receiving field declared as `f64` instead of `Displacement`.

### Build and artifact decisions

- Keep reusable Behaviors and Drivers as ordinary Cargo packages.
  The complete Project requires no authored Cargo workspace.
  Phoxal resolves the assembly and generates one application per executable System and execution target, and Cargo owns Rust dependency resolution and compilation.
- Use a shared managed ARM64 Linux builder for Virtual Linux, Jetson Orin and Raspberry Pi simulation and hardware builds on Apple silicon.
  Give each supported target a Phoxal-owned, versioned profile that identifies its OS, architecture, toolchain, sysroot, native dependency sources, and execution backend.
  For Raspberry Pi 2 Model B Rev 1.1, build for `armv7-unknown-linux-gnueabihf` against a pinned Raspbian Trixie ARM32 sysroot.
  Run Pi simulation applications in ARM32 QEMU user mode inside a managed ARM64 guest.
  Run hardware candidates natively on the Pi.
  For Jetson Orin Nano Super, build in Ubuntu 24.04 ARM64, run simulations in an ARM64 Linux guest, and run hardware candidates natively on the Jetson.
  Pin and qualify vendor userspace libraries against the supported Jetson Linux release as required by the Driver.
  Keep CAD, physics, rendering, and simulated sensor generation on the workstation.
- Show development freshness in Studio as **Current** or **Outdated**, separately from test outcome.
  Use named versions at release.
  Internal fingerprints still identify captured source, its build inputs, and the Run for admission, diagnostics, and machine-readable reports.
- Keep distinct simulation and physical executable artifacts.
  A named portable ZIP preserves the frozen Project and its resolved dependencies, selected simulation and physical artifacts, required assets, lockfiles, build provenance, target requirements and matching evidence where available.
  Reuse existing artifacts when creating a release and exclude credentials, VM images, caches and machine-specific peripheral bindings.
  Preserve the exact tested inputs and outputs through release, independently of Git tags.
  Prepared simulation artifacts retain their generated Cargo lockfiles, and Scenario reports identify the matching lockfile and executable digests for each captured Host.
  The standalone `build` command compiles a saved System and exports the exact executable, Cargo lockfile, and build receipt.
  A trusted local CLI build verified the output against its receipt and exercised a compiled Controller whose constructor fails during a Run.

Keep native dependency declarations in Rust package metadata.
Resolve environment-specific APT selectors against the authored Host target for System builds and against the managed Ubuntu environment for Scenario programs and Cargo build dependencies. [Cargo requirements](WORKBENCH.md#current-cli-workflows)
Use compact, integrity-verified VM images downloaded on demand and private temporary build and execution state.
The current Pi setup acquires its official pinned inputs on demand and provisions ARM64 build tools separately from its read-only ARM32 sysroot.
The managed builder includes `pkg-config` and passes Pi-specific lookup paths and C compiler flags to Rust build scripts.
Native build scripts and procedural macros keep the shared Linux builder's paths.
Studio checks declared ARM32 build and simulation runtime packages against the pinned image.
For extra packages, a disposable provisioning guest uses the Raspbian and Raspberry Pi signing keyrings and installs authenticated ARM32 or architecture-independent archives in a sysroot clone with networking disabled during package installation.
Provisioning preserves the pinned base packages and records the exact added package closure and archive hashes in the saved Project's dependency locks.
The offline builder and simulated Pi runtime mount the chosen sysroot read-only. [Derived Raspberry Pi sysroot review](DESIGN_REVIEW_EVIDENCE.md#provisioning-native-raspberry-pi-packages)
Clearing the build cache preserves the selection and requires the same archives to recreate the derived sysroot.
Portable releases preserve the native package selection used by each selected Raspberry Pi simulation Build, passing Scenario, or physical candidate. [Simulation release and rebuild review](DESIGN_REVIEW_EVIDENCE.md#restoring-raspberry-pi-package-locks-from-a-release)
Package locks are restored inside the extracted Project, where subsequent builds use their version and archive identities.
Physical candidates seal the target sysroot package selection independently of the runtime package requirements checked on the Development Host. [Hardware release and rebuild review](DESIGN_REVIEW_EVIDENCE.md#restoring-hardware-build-dependencies-from-a-raspberry-pi-release)
Qualify further native packages against their physical Host profiles.
A portable release can capture exact Library and SDK sources, linked Projects and standalone participants alongside the saved Project.
Reference-only sources retain exact restoration paths and checksums, and release admission excludes artifacts that depend on those omitted sources.

#### Host qualification reported on 2026-11-29

The refinement records a separate worktree experiment at `261e8adf` in which both physical boards ran off-device builds of the generated light-strip application and produced the same results across 159 callbacks with simulated outputs.
The Raspberry Pi board was Rev 1.1 (`a01041`) with Raspbian 13.6 Trixie, 32-bit `armhf`, and glibc 2.41.
Its executable ran in ARM32 QEMU and on the physical Pi, where a separate `libusb` executable also ran.
The Rust and `libusb` fixture took 8.1 seconds to cross-build in the ARM64 VM and 6 minutes 24 seconds to cold-build in QEMU.
The Jetson ran Ubuntu 24.04.4 ARM64 with glibc 2.39 and Jetson Linux 39.2.0.
The exact managed VM build ran on the Jetson, a separate VM-built `libusb` executable ran, and the CUDA 13.2 Driver API detected its GPU.
Generated physical application transfer and execution, real peripherals, and GPU workloads remain unqualified.

#### Development Host service

Prioritize the complete design and simulation workflow for a new robot while physical qualification uses the available Raspberry Pi, Jetson, LEDs and DC motor.
Use a persistent `phoxal-host` service and an authenticated Zenoh management connection independent of the running application and camera traffic.
The service owns OS, architecture and hardware inspection, physical resource discovery, supervision and application logs.
The captured hardware application manifest carries runtime APT requirements aggregated from the selected Driver, Controller and Behavior dependency graph.
`check --physical` compile-checks the selected hardware Driver packages, Controller, Behaviors and typed connections together for each System's authored Rust target.
A mixed Scene checked the Pi ARMv7 and Jetson ARM64 Systems independently, including an external Project-owned System.
The physical check rejected a Controller compile error specific to ARMv7 and incompatible typed ports between otherwise valid packages.
`host bindings` reports the exact authored Driver occurrence, requirement, local interface and reachable interfaces on the selected logical Host.
A fixture with two Driver occurrences on a shared RS485 bus reported one interface group with two RS485 endpoints and the USB port reached through an adapter.
An unreachable GPIO requirement failed before producing a report.
The SDK hardware provider contract accepts shared typed Ports and explicit resources.
Button Indicator used injected GPIO handles in a local harness, with zero I/O during construction and exact switch and lamp behavior during callbacks.
Swapped GPIO input and output handles failed at compile time, and a failed read left the pending output command intact.
Button Indicator declares `Hardware` as its provider in Cargo metadata.
The physical System and standalone Driver checks verify that this type implements the SDK provider with the Component's shared Ports, including a Driver with no authored software links.
An incompatible Ports type and a malformed provider path were rejected in the ARMv7 CLI review.
The physical System check also generates a typed application constructor for Systems whose Drivers declare Providers.
It binds each Provider's typed resources by Driver occurrence and authored requirement ID, and uses the authored Controller, Behaviors and internal port links.
Build and Describe leave the resources idle, and Boot constructs the selected Provider.
The Button Indicator constructor compiled for Raspberry Pi ARMv7 and ran in a separate local build with synthetic GPIO.
The authored links sent the press and release through the Behavior, producing the expected lamp values, and a read fault released both resource grants and retired the application.
The Host resource owner implements the SDK's scoped grant interface and keeps the handles inactive until explicit activation.
The generated application and the Host reject missing, extra, unconsumed, repeated and wrong-direction grants before any physical operation.
With the generated application and fake endpoints, Describe and Boot performed zero I/O.
After a read fault, lease retirement revoked the handles, wrote the configured safe output once and released both endpoint operations.
Focused checks rejected conflicting allocations and confirmed that one failed safe write does not suppress the others.
The GPIO LED bench exports its scoped `indicator/output` requirement and the reachable Host interface `computer/gpio` with `host gpio-requirements`.
Outside the Project, a Host-local configuration records the selected connector, chip label, line offset, optional line name, direction and safe output value.
`phoxal-host gpio inventory` reads Linux chip and line metadata.
`phoxal-host gpio review` checks exact requirements, current availability and exclusive selections without reserving or driving a line.
The public CLI was exercised in an isolated ARM64 Linux guest with an emulated eight-line PL061 controller and the request exported from the saved Pi bench.
It accepted the free line, rejected an absent offset, a mismatched line name and a line held by a second process, then accepted the line again after release.
The before and after inventories matched.
The Linux Host resource owner now reserves reviewed GPIO lines exclusively without setting their direction or requesting an initial output value.
The owner rechecks chip and line identity on the opened device before asking the kernel for the reservation.
A cold Driver receives its scoped handles but cannot read or write through them.
Explicit activation configures the directions, sets each output's safe value and grants authority after configuration succeeds.
Release first revokes the Driver handles, then writes safe outputs and closes the kernel descriptors.
The electrical state after the descriptors close depends on the board and circuit. [Linux GPIO line request](https://docs.kernel.org/userspace-api/gpio/gpio-v2-get-line-ioctl.html)

In the ARM64 Linux guest, the PL061 kernel driver held both reservations without changing their direction and rejected a second claim using a still-matching but stale review.
The virtual output started low, went high on a granted write and returned low on release.
The old handles lost authority and the kernel admitted a new reservation.
A fault fixture confirmed that a configuration failure retires every grant before the application can perform I/O.
The Host service still needs to connect this boundary to authenticated execution, and the same lifecycle needs verification on a physical board.
The approved service checks installed packages against those requirements, including version and architecture, and reports results to Studio and CLI.
The local package inspection and offline report admission provide the same verification rules used by the authenticated candidate check.
The local `phoxal-host inspect` entry point accepts a schema 1 JSON request and reads Linux OS-release data, native Debian architecture, and installed package state.
`phoxal-studio host requirements` emits that request from the saved System's selected hardware target and target-filtered runtime APT declarations.
Separate Pi and Jetson Projects produced the matching target, an exact version pin, and the selected Behavior package requirement.
Their requests excluded a declared build-only package.
Package fixtures verified installed, missing, wrong-version, wrong-architecture, and unavailable inventory outcomes.
The macOS process returned the typed unavailable result, and the Linux implementation compiled for ARM64 and ARMv7.
Inventory response admission checks the exact requested target, ordered package selectors and installed evidence within a fixed byte budget.
`phoxal-studio host verify <project> --report <file>` admits saved package observations against the same target and runtime requirements used by `host requirements`.
It emits admitted evidence as JSON and requires a matching native architecture and all declared runtime packages for a successful exit.
Offline CLI fixtures for Pi and Jetson accepted matching reports and returned failure with valid JSON for unavailable inventory or unmet requirements.
The CLI rejected inconsistent package evidence, changed selectors, wrong targets and invalid report files before emitting a report.
The Linux package probes share a five-second deadline and reap the child after timeout or oversized output.
Keep physical runtime package installation with the user in v1.
Defer remote shells, OS updates and automatic package installation to later work.
The Linux CLI stages hardware candidates using the exact ELF and Cargo lock digests in their manifest.
The candidate identity also covers the declared System revision, supported target, runtime APT requirements and authored GPIO requirements.
The store publishes a complete candidate atomically under its digest, with the files inactive.
Repeated requests reverify the stored bytes, and conflicting contents preserve the existing candidate for diagnosis.
The candidate inspector reuses the bounded package probe and reports against the exact stored requirements.
The ELF header check is shared with the managed simulation builder.

An isolated ARM64 Alpine guest staged real AArch64 and ARMv7 hard-float ELF fixtures without running them, retried with the same identity and rejected a changed lockfile without altering the store.
The candidate inspection reported unavailable package inventory in the guest and preserved the candidate ID.
Concurrent store tests converged on one candidate and rejected symlink inputs and corrupted stored contents.

`phoxal-studio build <project> --physical --output <new-directory>` exports a native Linux application with its exact Cargo lock and schema 1 hardware manifest.
It resolves one saved System and composes hardware Driver Providers, Controller and Behaviors using the authored typed connections.
The exporter captures runtime APT selectors, scoped GPIO requirements and the source revision, then publishes only after checking that the saved definitions, assets and compiler inputs still match.
The managed Jetson builder uses Ubuntu 24.04 ARM64, and the managed Raspberry Pi builder uses the pinned Raspberry Pi OS Trixie ARMv7 sysroot.
The Pi builder verifies the EFI store by content and file identity so macOS provenance metadata can update after setup without invalidating the installation.
The exported application opens a private local GPIO connection to the Development Host before it accepts Driver callbacks.
The Host broker checks exact occurrence scopes, requirement names and directions, and holds GPIO access until its supervisor authorizes activation.
The Linux launcher reopens the verified staged executable bytes and manifest together, then checks the target OS, package architecture, required versions, and GPIO selections.
It runs the exact executable through the OS package of Bubblewrap with private user, PID, mount and network namespaces.
The application sees a read-only root with system libraries, a synthetic device directory and one private GPIO socket, and the launcher closes inherited descriptors beyond the dedicated callback and diagnostic streams.
If the Linux sandbox cannot start, the candidate fails preparation.
`phoxal-host candidate prepare` exercises this path locally and releases the cold candidate after initialization without granting GPIO authority.
For a process and resource connection admitted by its caller, the supervisor checks every slot's SDK identity and waits for every startup callback while the GPIO grants are cold.
A GPIO read or write attempted during initialization prevents activation even if the Driver ignores the denial.
The compiled application sends the Host each Driver period and the step frequencies from the Controller and Behavior types during startup.
The Host chooses exact callback boundaries on its monotonic clock, polling programs in slot order before any Drivers due at that boundary.
An event-only program is polled on the same boundaries.
Logical timestamps use the scheduled boundary and wall-clock deadlines bound the callback exchange.
A missed boundary or callback failure stops the hardware test instead of replaying expired work.
The resource channel has its own supervisor and revokes grants on Stop, a malformed or lost connection, or failed I/O.
Explicit Stop, including a management-side interrupt of native callback I/O, restores configured safe outputs and reaps the process.

The saved GPIO LED bench exported native ELF candidates for Jetson ARM64 and Raspberry Pi ARMv7.
An isolated Linux guest staged both managed exports and verified that the stored applications stayed inactive.
In the ARM64 guest, a test launcher reopened the managed Jetson candidate from the store and passed it through the Linux supervisor.
The saved Blink Behavior drove a virtual PL061 GPIO line through Linux device I/O, and Stop released the line.
A recorded output separately confirmed the configured safe value on explicit Stop and after an injected write failure.
An application that ignored a denied write during its constructor failed preparation without changing the output.
A five-second Driver callback stall was interrupted from the management side, and the supervisor restored the recorded output to its safe value before returning.
An Ubuntu 24.04 ARM64 guest ran `candidate prepare` under an unprivileged Host account with the distribution's Bubblewrap package.
The saved candidate initialized twice without enabling GPIO or retaining the virtual line.
The guest rejected a candidate for the wrong native architecture, a Driver that attempted GPIO during its constructor, and launch without Bubblewrap.
A confined Driver could not open the Host GPIO device directly, read a Host file or inherited descriptor, see the Host environment, or connect to a listening Host loopback service.
The same launcher and explicit activation API ran the authored Blink Behavior through the virtual PL061 GPIO broker and released the line on Stop.
`candidate run` explicitly authorizes a timed local test and returns its stop reason and callback counts after cleaning up.
The Host account serializes preparation and execution across its stores, and Stop made through the terminal signal handler can interrupt a pending callback.
In an Ubuntu ARM64 guest, a 30 Hz Blink Behavior and a 100 Hz Driver produced the expected 245 boundaries and 449 callbacks over a 2.05-second test.
The virtual GPIO line changed in the authored sequence and was released when the duration expired.
The guest stopped active tests on both SIGINT and SIGTERM, rejected concurrent preparation from a second store, and released GPIO after an intentionally stalled Driver missed its deadline.
The managed Raspberry Pi builder also exported the candidate with the cadence handshake for ARMv7.
The local enrollment CLI creates a persistent endpoint identity with separate Host and workstation keys and certificates.
It exchanges two public files and requires independent fingerprint confirmation on both computers.
An invitation expires after 15 minutes and is consumed atomically with the Host's approval.
Reset clears approved workstations and pending invites while preserving the Host identity.
The state directory and record require private ownership and permissions.
A Linux ARM64 guest issued an invitation, a macOS workstation produced the public response, and the Linux Host approved it and rejected replay.
The saved credentials passed a mutual TLS handshake restricted to the enrolled roots.
The same handshake rejected a different Host certificate, an unapproved workstation, and a mismatched server name.
The Host CLI compiled for Raspberry Pi ARMv7, and its enrollment flow ran on macOS and Linux ARM64.

The Linux management service runs Zenoh requests through per-connection private sockets bridged over mutual TLS.
The TLS configuration uses only the saved enrollment roots because Zenoh 1.9's outbound TLS implementation combines its default public roots with the configured roots. [Zenoh 1.9 TLS source](https://github.com/eclipse-zenoh/zenoh/blob/1.9.0/io/zenoh-links/zenoh-link-tls/src/utils.rs#L349-L358)
The Host reloads its approval list for each connection and checks it again before replying.
An enrolled workstation can use Studio's `host status` command or `phoxal-host service inspect` to read the Host fingerprint, service version, architecture, and operating system.
A macOS workstation used both commands against an Ubuntu 24.04 ARM64 guest and received matching results.
The guest refused plaintext, a workstation enrolled against a different Host certificate, and a workstation awaiting approval.
The running guest service refused a revoked workstation, accepted the same workstation after reapproval, and removed its temporary sockets on SIGTERM.
Studio's `host stage` command and `phoxal-host service stage` transfer a saved hardware build through the same authenticated channel.
The Host receives bounded, ordered chunks into a temporary file and rechecks workstation approval and artifact identity before publishing the verified bundle to the private candidate store.
The Host admits one transfer at a time while status inspection remains available on other connections.
In an Ubuntu ARM64 guest, the service stored the exact build of the GPIO LED bench and returned the same candidate ID on retry.
An interrupted or incomplete transfer left the candidate store empty in the Linux test, and the guest rejected an unapproved workstation and a changed exported lockfile.
The stored application remained inactive, and the service compiled for Raspberry Pi ARMv7.
An enrolled workstation can check a staged candidate with `phoxal-studio host check-packages` or `phoxal-host service check-packages`.
The Host reopens the stored candidate and probes its declared package requirements.
The workstation verifies the returned candidate ID, target, requirements and reported readiness against its local export.
In an Ubuntu ARM64 guest, both CLI commands returned matching evidence for the staged GPIO LED build.
A separate staged fixture named an absent package and returned the exact missing requirement with a nonzero exit status.
The guest refused the same inspection before the fixture had been staged.

Studio CLI can request cold preparation of the exact staged candidate through the enrolled Host service.
The Host owns the local GPIO binding file and reuses the production package checks, confinement and resource broker.
The prepared application persists across requests with a two-minute lease and no GPIO authority.
Status reports preparation, readiness, stop or fault from the Host's current test.
The initiating workstation may stop the selected test by its ID from a new authenticated connection.
The Host also releases preparation on workstation revocation and on service shutdown.
In an Ubuntu ARM64 guest, the enrolled Mac prepared the GPIO LED build and observed two initialized slots while the kernel reported a reserved input line.
The guest refused a stale test ID, a Stop from a second approved workstation, and preparation with a missing package.
The virtual GPIO line was released on Stop, workstation revocation and SIGTERM.
The same workstation can explicitly authorize timed autonomous execution of a ready test by its ID.
The Host reports activation in progress separately from active execution.
The native scheduler runs the prepared candidate with the same Driver and Behavior cadences used by the local Host command.
An authorized timed test continues on the Host across workstation disconnects and reconnects.
Stop, expiry, authorization revocation, service shutdown and callback faults revoke GPIO authority and release the candidate.
Retrying an accepted activation preserves the same run and deadline.
From macOS Studio CLI, an Ubuntu ARM64 guest ran the GPIO LED build for 2.05 seconds, completed 245 schedule boundaries and 449 callbacks, and produced the expected high, low and high output sequence on an emulated PL061 line.
The guest refused activation by another approved workstation and refused a repeated request after the test had stopped.
A remote Stop interrupted a deliberately stalled callback, and the guest confirmed that the line was released.
The guest also released GPIO on callback deadline expiry, workstation revocation during execution and SIGTERM during execution.

Studio CLI and the native Hardware workspace also support supervised execution of a ready test.
The Host requires a single-use renewal from the preparing workstation before its two-second monotonic authorization expires.
Checking status, retrying activation and reconnecting do not restore supervision.
The supervised test also retains its original maximum duration.
An enrolled Mac kept a supervised test active beyond the initial authorization window in an Ubuntu ARM64 guest.
After the Mac's supervising process was killed, the Host reported expiry and the guest confirmed release of the emulated GPIO line.
The same session also verified refusal of an observer's activation, refusal to switch a supervised run to autonomous execution, and release at the maximum duration with supervision connected.

The native Test workspace keeps Simulation and Hardware in separate destinations.
Hardware builds the saved Project System, transfers its exact executable and lockfile, checks installed packages, and observes the enrolled Host's preparation, activation, stop and fault states.
The workstation stores the selected endpoint outside the Project source.
Studio defaults to supervised execution and describes each mode's disconnection behavior beside the maximum duration and mode-specific activation button.
In native macOS Studio, a supervised test remained active until a desktop Stop and released its GPIO reservation in the guest.
Suspending Studio during a second run let the Host expire supervision, and resuming Studio displayed the confirmed release and expiry reason.
Dark and light review at 1024 × 640 kept the actions visible and corrected the maximum-duration label wrapping.
The disconnected form places recovery guidance and a disclosure for the connection diagnostic next to Connect.
The initiating workstation remains in Hardware while the Host reports preparation or execution, or while release is unresolved.
In native macOS Studio, the GPIO LED Project built, transferred, checked packages, and prepared and ran against an enrolled Ubuntu ARM64 guest with an emulated PL061 line.
The guest observed output changes and release on a desktop Stop and on a five-second timer.
Studio blocked Quit during cold preparation, distinguished the release request from the Host's completion, and reopened Simulation afterward.
Native review covered dark appearance at the large default window and light appearance at 1280 × 800 and at the 1024 × 640 content minimum.
The compact review corrected horizontal clipping after resize, and the final pass kept the duration, authorization warning, and release actions in view.

The current Host service ran on the Raspberry Pi 2B and Jetson Orin Nano and enrolled the Mac through temporary loopback SSH forwards.
Both physical boards stored their respective GPIO LED artifacts with matching executable and Cargo lock hashes and reported matching package requirements.
The Raspberry Pi exposes a compatibility symlink from `gpiochip4` to `gpiochip0`.
Inventory now lists actual GPIO character devices and the verified Pi inventory contained its single controller with 54 lines.
The Host probes Bubblewrap with a fixed system executable using the candidate confinement settings.
On the Pi, the Host reported the missing Bubblewrap executable.
On the Jetson, the Host reported the denied loopback setup operation inside the sandbox probe.
Native Studio displayed the Jetson diagnostic and left preparation unavailable after the transferred candidate's package check passed.
The 1024 × 640 dark pass kept the setup message, details, and recheck action visible.
The physical-board sessions stayed inactive throughout qualification.

The Raspberry Pi sandbox check passed after installing the Raspberry Pi OS Bubblewrap package.
The Jetson check passed after updating Bubblewrap and loading Ubuntu's packaged AppArmor profile for `/usr/bin/bwrap`.
The Jetson retained its global AppArmor restriction on unprivileged user namespaces.
Both boards run the V1 Development Host as an unprivileged systemd service bound to loopback.
Through SSH forwards, the enrolled Mac verified Host identity, sandbox readiness, candidate bytes and runtime packages on each board.
Both services were installed without GPIO bindings, and their Hardware Test status showed no run.

The generated hardware application now reports a typed catalog for an executable Controller's public Rust group and for the authored exports of a declarative Controller.
An enrolled workstation can inspect the catalog by exact prepared test ID without creating execution authority.
The catalog contains public names and payload shapes, while the application's slot addresses remain inside the Host.
The generated application installs one ingress route for each public Command input and refuses a second producer for the same destination.
From the macOS CLI, an Ubuntu ARM64 guest prepared separate GPIO LED candidates with declarative and executable Controllers.
The CLI returned the declared Boolean payload shape, rejected stale test IDs and retained the admitted catalog after the Host released the test.
The guest refused a duplicate producer before activation and reported the public Command's name and the conflict.
The supervising CLI now accepts bounded JSON lines for this test's public Command inputs and reports staged, rejected or unconfirmed receipts.
The Host validates the exact test, workstation credential, single-use lease renewal and deadline before queueing work on the hardware scheduler.
The generated Rust endpoint validates the payload before staging it.
The Jetson Orin Nano and Raspberry Pi 2B were updated to the Host revision with supervised Controller commands.
Each board received its target-specific build of the executable Controller GPIO LED bench.
The enrolled Mac verified the staged executable, Cargo lockfile, manifest, installed packages and sandbox readiness through SSH.
Both V1 Development Hosts had no GPIO bindings or active Hardware Test.
In an Ubuntu ARM64 guest with an emulated GPIO line, the CLI exercised both a declarative export and an executable Controller that forwards the same command stamp.
The continuous command expired and its configured output returned low while supervision remained connected.
The original discrete fixture consumed one command and held its effect until the next command.
The current light provider uses the bounded effect described below.
The guest refused stale test IDs, nonpublic ports, a State used as a Command and an invalid payload.
An authenticated request held in transit beyond its lifetime was rejected without raising the emulated GPIO.
The CLI also refused to start a command supervisor over an active autonomous test.
Loss of the supervising process expired authority and released the emulated GPIO reservation.

The enrolled CLI can read a test's latest public Controller State and up to eight recent Events per output.
The Host captures those publications without adding a consumer to the application's port queues.
Reads are non-consuming and do not participate in supervision.
The CLI reports sample freshness, timestamps, run and Host generations, and explicit eviction and capture omission counts.
In an Ubuntu ARM64 guest, a second enrolled workstation observed an executable Controller's requested State and received Events while the first workstation supervised it.
The observer could not Stop that test or read a Command or an internal port.
The requested State expired after the emulated GPIO returned low, and repeated reads returned the same eight retained Events with eviction counts.
After Stop the guest confirmed GPIO release, and the CLI retained the previous samples until a new test was prepared.
The management client preserves the received result if closing the connection reports a reset.
After the correction, the guest passed the Host tests and twelve consecutive repetitions of the transfer test that had reported the intermittent reset.
Native Studio shows the test's public State and Event ports under **Controller → Outputs**.
The panel separates live, stale, last received and retained values, shows publication time and validity, and puts the event eviction count above the list.
Studio built, transferred and prepared the GPIO LED candidate in the Ubuntu ARM64 guest and sent a continuous command from **Commands**.
The guest's emulated GPIO changed high and returned low, and Studio displayed the published State live, stale while the test remained active, and retained after **Stop Test**.
After the Host confirmed release, the Event view showed eight retained publications and the Host's count of older evictions.
Dark and light native review covered 1440 × 900, 1280 × 800 and the 1024 × 640 minimum.
The compact review corrected wrapping in the Event rows and verified that all eight rows are reachable by scrolling while the Hardware Test header remains fixed.

On 2026-12-01, the Jetson Orin Nano and Raspberry Pi 2B received the Development Host revision with public Controller output observation (`eaa280e2`).
Both services started with their existing loopback enrollment, passed the sandbox check and accepted their target-specific GPIO LED bench build with public `requested` State and `received` Event outputs.
The enrolled workstation verified each stored executable, Cargo lockfile, manifest and runtime package report.
The Jetson candidate is `6a6d4bee0f453be0de18e076c0d94db25492f528d9d8b086bdfc2da490f89312`.
The Raspberry Pi candidate is `bdb344522a870eaa25e2b4848df7a1b220b300cbe02e5f3d2a9431067d9f522d`.
Both services had no GPIO bindings and reported no Hardware Test run after staging.
Physical I/O qualification remains open.

The native Hardware Test workspace discovers the public Command inputs for the exact prepared test and generates fields for its Rust payload shape.
The engineer chooses the command value, delivery mode and lifetime before sending it through the test supervised by the current Studio window.
The page separates the active editor from activation confirmation and retains the last receipt with the terminal test result.
While a test is active, Stop remains in the Hardware Test header as the body scrolls.
Native macOS review covered dark appearance at 1440 × 900 and 1280 × 800, and light and dark appearance at the 1024 × 640 content minimum.
An explicit command from Studio reached the executable Controller in the Ubuntu ARM64 guest and the emulated GPIO changed high and back to low.
An invalid lifetime disabled Send and showed the allowed range separately from the prior receipt.
Stop from a scrolled position returned the page to the confirmed release and last command receipt.
The review instance closed after release.

#### Raspberry Pi LED and button bench on December 2

The physical bench bound the red LED to GPIO17, the blue LED to GPIO26, and the button to GPIO18 on the Raspberry Pi 2 Model B.
An input-only probe with both pull directions measured that the button drives GPIO18 low when pressed.
The installed Development Host initially rejected the current candidate at its SDK compatibility check.
Replacing the Pi's Development Host with the matching ARMv7 build allowed it to initialize the same three slots.
The first active run at a 10 ms cadence missed a callback deadline and released the outputs.
The revised 40 ms bench candidate `64705392c680299249b97fd25f056dde1c971a739da09a0f0803489a970a3f41` reached Ready with all three slots and was released with outputs disabled.
The Pi returned to its normal enrolled service with no active run, and GPIO17 and GPIO26 read low.
A second supervised session ran the same 40 ms candidate on the physical Pi.
The red LED blinked and the blue LED lit only while the engineer held the button.
The Controller published fresh `pressed` samples of false, true and false at 11.84 s, 19.96 s and 20.72 s of logical time.
Independent pin reads observed GPIO17 toggle, GPIO18 go low while pressed, and GPIO26 return low on release.
The Host confirmed Stop after 1,030 boundaries and 3,090 callbacks.
The normal enrolled service resumed with no active run, the temporary GPIO bindings were removed, and both LED pins were verified low as inputs.

## December 1 refinement priorities

Both reviews confirm the current architecture and prioritize completing the robot authoring and qualification workflow.
Studio now defaults to millimetres and displays the Design scope, definition name and actions in one row above the contextual tools.
New Sketches start with the viewport plane picker.
Native review saved and reopened a rectangle on YZ, then created a circle on the bracket's exact top face at 18 mm after the worker rejected a curved surface.
The Sketch viewport now supports double-click editing of contour line lengths and arc radii, rectangle width and height, and circle diameters.
Native review verified linked extrusion regeneration, the original arc endpoints and both cutouts of the mounting bracket.
Extrude and Revolve now offer New Solid, Join, Cut and Intersect in the same task panel.
The exact preview follows the current profile, operation and Target Solid.
The native bracket review exercised all four Extrude previews, applied and saved a through cut, selected a Fillet edge directly, and applied a separate Revolve Cut.
Select starts active in the Design viewport and Transform objects shows the gizmo on demand.
The Sketch toolbar now applies Horizontal and Vertical directly to straight contour segments and exposes Coincident for open-path endpoints.
Coincident keeps the second endpoint in place and joins the paths at one authored vertex.
If that closes a valid contour, the Sketch exposes the profile for Extrude or Revolve.
Sketch Editing keeps Finish Sketch as its primary action and allows independent temporary collapse of the Component Browser and Sketch Palette.
Follow with automatic closed regions, direct multi-selection and editing, and stronger feature lineage in the CAD Timeline.
Design now puts the active definition, occurrence path, return action and Project definition choices in the same navigation control.
The Assembly Browser and Component Browser follow the active scope, and empty groups start collapsed.
Component Design keeps separate group disclosures for Solid and Mechanics so long Sketch lists leave room for geometry and joint work. [Motor Browser review](DESIGN_REVIEW_EVIDENCE.md#component-browser-navigation-for-the-rs-pro-motor)
The Solid toolbar moves whole groups into **More tools** at compact widths, and the Design Inspector follows the selected geometry and keeps it visible in the viewport.
The [native design review evidence](DESIGN_REVIEW_EVIDENCE.md) tracks the requested capture set and documents the current CAD states.

The [supervised Raspberry Pi follow-up](#raspberry-pi-led-and-button-bench-on-december-2) verified both LEDs and the button and confirmed that Stop released the outputs.
Qualification for additional physical targets and resource transports remains open.
State and camera inputs expose the source capture time and exclusive deadline.
Depth Obstacle and Battery Reserve preserve that time and cap each derived State at the input deadline.
Wheel Odometry uses the earlier deadline of its paired Encoders, and Joint Position caps velocity by both the target and Encoder deadlines.
The camera regression verifies that a frame captured at 24 ms yields an estimate that expires at exactly 48 ms in both Trusted Local and managed Linux execution.
The Development Host enforces individual GPIO demands on its monotonic test clock and restores configured safe values independently of Driver writes.
An enrolled ARM64 Linux guest with an emulated PL061 line verified that a 500 ms LED demand returned to its safe value while the test remained active.
The same bench verified that renewing the same value preserves it until the replacement deadline.
The resource-worker tests cover idle and partial application frames, rejected expired writes and capping GPIO demands at the test deadline.
Physical board qualification and equivalent resource-level expiry for other actuator transports remain open.
Studio exports the saved System's RS485 requirements by shared bus, including both Robot V1 wheel Drivers on the selected Host's USB interface.
The Linux Development Host reviews one explicitly selected serial device identity per bus and rejects missing aliases, transport mismatches and assigning the same device to independent buses.
The review inspects Linux serial device metadata without opening the connection.
An emulated ARM64 Linux Host verified the Robot V1 review, aliases for a synthetic USB serial node, and selection of a native UART.
The guest lacked the FTDI kernel driver, so actual USB serial access remains unqualified.
The explicit serial access check validates device identities around opening the selected ports and releases all claims before returning.
An emulated ARM64 Linux Host confirmed a native UART access check, rejection of an existing lock, and release after a subsequent port failed to open as a tty.
The UART settings were unchanged and the emulated UART saw no traffic.
Hardware Build captures exact serial requirements alongside GPIO and includes both in the staged candidate digest.
The Development Host supplies a scoped receive-only grant to one Driver per bus, with a nonblocking read limit of 256 bytes.
An authored mixed GPIO and RS485 candidate built for Jetson, staged on an emulated ARM64 Linux Host, and completed cold initialization with Driver I/O disabled.
Its Driver received six bytes from a second emulated UART across two writes and multiple bounded reads during a 900 ms active test.
The negative run without input faulted as designed.
The mixed candidate released the GPIO lines and tty after both runs, restored the original tty settings, and sent no serial bytes.
An enrolled macOS workstation also transferred, prepared, activated and stopped that candidate through the Host service.
The Host confirmed Stop after 65 callbacks, and the guest verified release of both resource types.
The native Hardware Test workspace lists the candidate's GPIO and RS485 requirements, distinguishes the local build from the stored copy, and identifies the prepared state as disabled for Driver I/O.
The [mixed candidate design review](DESIGN_REVIEW_EVIDENCE.md#mixed-gpio-and-rs485-hardware-candidate) verified the build, transfer, package check, disarmed preparation and release across the three desktop review sizes.
The Development Host can also issue addressed DDSM115 status queries on a shared bus, with one Host-owned transaction in flight and exact occurrence-to-station grants.
A managed build with two Driver occurrences shared one emulated UART on an ARM64 Linux Host.
During a 740 ms active test, a fixture answered 41 addressed status requests in alternating order and deliberately split each reply across two writes.
Both Drivers verified their own station and monotonic sample times.
The negative runs faulted on a silent station and a correct-checksum reply from the wrong address.
Cold initialization sent no frames, and the Host restored the tty settings and released the reservation.
The mixed GPIO and receive-only serial candidate also passed again with the shared-bus implementation.
The Host now supports opt-in DDSM115 velocity grants with commissioned speed limits, verified velocity mode, and per-station deadlines.
A two-station ARM64 Linux fixture sent two velocity demands and stopped calling the resource channel.
For 220 ms validity windows, the Host sent each brake request about 190 ms after its station's status request while the authorized test was still active.
An independent Stop run sent both brake requests, and a corrupt velocity reply triggered braking of the potentially moving station.
Suppressing brake replies produced an unconfirmed-braking fault for both stations.
The resource-worker regression also verified braking during a partial application frame before the frame watchdog retired the channel.
The Host restored tty settings and released the reservation.
The saved Robot V1 System builds a Jetson hardware artifact that uses the shipped DDSM115 velocity Provider for both wheel occurrences.
Cold preparation rejects the default 45 ms two-station budget before sending frames because it exceeds the authored 30 ms Encoder freshness interval.
The Host accepts an explicit commissioned reply budget and reserves both braking slots.
At 3 ms in the virtual ARM64 UART bench, the authenticated Controller issued +40 and −35 RPM and observed each signed speed with the corresponding angle and original 30 ms sample lifetime.
The wire trace showed one drive and one brake for each station in the expiry and explicit Stop runs.
The fixture uses a virtual UART under a USB-style device name to exercise the saved Jetson binding.
Qualification still requires actual USB adapter timing, controlled physical LED and motor sessions, and measured wheel stopping.
The [shared Library odometry Behavior](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/behaviors/differential-drive/README.md) now reads both encoders on the saved Robot V1 System.
A baseline with identical-timestamp matching published no odometry on the emulated RS485 bus while both encoders were fresh.
The revised Behavior aligns wheel samples within 10 ms and gives the estimate the earlier capture time and the earliest applicable deadline.
The saved Jetson artifact reported 0.198 m/s for virtual +40 and −35 RPM wheel inputs and preserved the original 30 ms lifetime.
The same System passed its [ground Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/drive_distance.scenario.xml) in native Studio and native CLI runs.
At the 150 mm odometry stop threshold, the model's chassis had moved 152 mm, and the post-command overrun was 15 mm.
See the [full-window ground trial evidence](DESIGN_REVIEW_EVIDENCE.md#robot-v1-measured-drive).

For raw USB, `phoxal-host usb inventory` reports the controller, companion root hub, connector chain, and cached descriptors independently of the current enumeration address.
`phoxal-host usb review` resolves one connected device from explicit Host-local boot and operating identities without opening USB.
The ARM64 Linux guest verified that a reviewed device changed from USB address 002 to 004 on its original connector after disconnect and reconnect.
The review rejected the peer on the next connector, the absent device, and a selection that matched both devices.
The explicit USB access check pins and verifies the reviewed character device, takes the advisory reservation, and closes it before returning.
Serial reservations reuse the same pinned-open logic and retain their tty-specific configuration and exclusive access checks.
The ARM64 guest verified access before and after USB re-enumeration.
It rejected an existing reservation and a substituted character device at the expected USB path, then verified access after restoration.
The [Host-local USB workflow](WORKBENCH.md#review-a-native-usb-device-on-the-development-host) describes the selection format.
The saved Robot V1 System continued to build its Jetson application with both RS485 wheel Providers.
The candidate captures authored USB requirements and the Development Host admits a verified descriptor only after activation.
The confined ARM64 Linux Provider received the USB character device while `/dev/bus/usb` remained hidden.
Preparation succeeded while the test device was reserved externally, activation rejected that reservation, and both duration expiry and confirmed Stop allowed immediate reacquisition.
See the [Hardware Test USB evidence](DESIGN_REVIEW_EVIDENCE.md#hardware-candidate-usb-admission).
An OAK USB device can change its enumeration during boot, so the review and eventual camera reader require explicit boot and operating identities for the selected connector. [Luxonis USB deployment guide](https://docs.luxonis.com/hardware/platform/deploy/usb-deployment-guide)
The saved Robot V1 gives the OAK-D Lite AF a dedicated cable on the Jetson without changing the existing shared RS485 route.
The measured-drive Scenario still passed at seed 7, and the same System built its Jetson application with both wheel Drivers.
The reviewed [DepthAI XLink source](https://github.com/luxonis/XLink/blob/def3760e05dba906b40326fa4d94291e5a4fb929/src/pc/protocols/usb_host.cpp) enumerates USB devices and opens them by discovery, while the Phoxal Provider receives one already-open descriptor from the Host.
Within an active Hardware Test, the Host treats a detached USB device as temporarily unavailable and admits a replacement only when it matches a reviewed identity at the selected connector.
The emulated ARM64 Hardware Test verified that a confined Provider could open both reviewed identities in one run and that a replacement with an unreviewed serial number was refused on the same connector.
See the [USB re-enumeration evidence](DESIGN_REVIEW_EVIDENCE.md#usb-re-enumeration-during-hardware-test).
A confined ARM64 candidate used libusb with discovery disabled to complete control and bulk transfers on both descriptors. [Native library transfer evidence](DESIGN_REVIEW_EVIDENCE.md#native-library-transfers-on-the-reviewed-descriptor)
An isolated prototype cross-built both descriptor entry points against DepthAI 2.32.0's XLink revision and exercised them through a Jetson Hardware Test candidate on emulated ARM64 Linux. [XLink descriptor evidence](DESIGN_REVIEW_EVIDENCE.md#xlink-descriptor-entry-points)
A matching DepthAI constructor cross-built and verified that a failed boot returns without requesting the operating descriptor.
The OAK-D Lite AF Library Driver shares typed camera ports between mapped simulation and a DepthAI worker that requests descriptors during active callbacks.
The physical build verifies 17 pinned vendor source and firmware inputs before compiling in the offline Ubuntu builder.
The saved Robot V1 builds with the camera and both DDSM115 Providers.
Its Controller routes `drive_request` through Depth-guided drive and Motion and reports obstacle, drive status, odometry and per-wheel encoder states.
The release-ready camera bench rejected an emulated USB serial device and released its USB reservation after the fault.
A local release carried the pinned inputs, re-exported byte for byte from the extracted Project without a native-input cache, and rejected a modified input. [Library Driver and release evidence](DESIGN_REVIEW_EVIDENCE.md#integrated-library-driver)
Measure camera timestamps, calibration and streaming on the physical OAK-D Lite, then qualify the combined perception and motion workflow with the released Driver.
See the [full-window Robot V1 wiring review](DESIGN_REVIEW_EVIDENCE.md#robot-v1-usb-wiring).
Qualify native resources on the actual USB and RS485 hardware with their vendor-library integrations.

Use the measured printed bracket and the combined differential drive, odometry, depth perception and manipulation workflow as acceptance gates.
Keep target dependency provisioning, camera fidelity, portable release closure, and retirement of obsolete runtime fuel fields in the implementation scope.
Simulation and physical Providers now share typed settings resolution for Rust defaults, Component configuration and System occurrence overrides.
The native Scenario and an emulated ARM64 GPIO Development Host both observed a `0.7 s` Component timeout and the `0.25 s` delay override on the right occurrence only.
The emulated Host rejected an incompatible unit during cold preparation and released its GPIO reservations after the supervised run.
Physical board qualification remains open.
`SetLight.effect_ms` bounds the light output from its publication time in both delivery modes.
The mapped simulator and GPIO providers use the earlier of that effect limit and the originating command deadline.
The simulation baseline stayed lit at 1.052 s after a discrete command with a 1 s deadline.
The corrected native Scenario measured light at 102 ms and observed it off by 282 ms for both a 250 ms effect with a 900 ms admission window and the inverse.
The ARM64 GPIO Development Host measured approximately 240 ms and 212 ms on the emulated line for the same two requests, with sampling and scheduling latency.
The line returned to its safe value while supervision remained active, and explicit Stop released it.
The actual LED and boards remain a supervised qualification session.
The latest architecture review prioritizes that session and the combined robot workflow.
The revision-checked CLI rejects replacements that would implicitly carry relationships onto changed indexed geometry.
On the disposable mount, the original CLI moved a line relationship when the polygon rotated its start vertex and moved an Equal diameter relationship when the cutouts swapped.
The guarded CLI rejected each implicit edit byte-for-byte and accepted explicit references to the original edge and cutout.
Studio and the CLI share analytic curve geometry, closed-outline recognition and cutout admission.
The same authored paths can become an independent profile or an explicitly placed cutout through a revision-checked Project edit.
Stable Sketch geometry identities and further consolidation of constraint editing remain open.
Keep the directed constraint model bounded and give equal dimensions a single authoritative value.
Qualify rigid STEP imports for mass, collision and measured fit, with separate authored moving bodies for actuation.
The [full-resolution camera profile](DESIGN_REVIEW_EVIDENCE.md#parallel-rgb-generation) identified serial RGB generation as the bottleneck in the headless native camera bench.
Disjoint RGB row tasks improved measured throughput from 0.297× to 1.86× real time and preserved the full Scenario pixel and timing trace.
On the saved Robot V1 assembly model, the native measured-drive Scenario ran with a disposable 1920 × 1080 RGB and 640 × 400 depth configuration.
That workload exposed repeated serialization and hashing of retained camera frames at every physics boundary.
Digesting the immutable pixels once per frame reduced the headless Scenario from about 107 s to 3.1 s for the same 1.161 s of simulated motion.
The three drive assertions and Joint trace were preserved, and Studio and the CLI reproduced the same new sensor trace.
See the [mobile perception benchmark](DESIGN_REVIEW_EVIDENCE.md#full-resolution-camera-tracing-on-robot-v1).
Profiling the same mobile Scene then identified serial depth ray casting as a major cost.
Using the bounded RGB worker pool for large depth frames improved warmed headless throughput from 0.42× to 0.61× real time and preserved the full rendered sensor trace.
An analytic camera index removed imported collision proxies from ray traversal and raised the same full-resolution workload from 0.57× to 0.91× real time in paired runs.
The [ray traversal evidence](DESIGN_REVIEW_EVIDENCE.md#camera-ray-traversal-on-robot-v1) records timing and trace parity.
The next integrated trial used a disposable Robot V1 copy to connect the modeled OAK depth stream to the Library Depth Obstacle Behavior and its typed Controller output to a ground Scenario.
At seed 7, a fresh 475 mm reading triggered the stop, and independent chassis truth measured 17 mm of overrun and 737 mm of spacing to the barrier centre after settling.
Moving the barrier from 0.90 m to 3.00 m removed the near reading through the drive deadline.
The Scenario parser now rejects a second direct System placement and points to the linked Scene for supporting objects.
See the [Robot V1 depth-stop evidence](DESIGN_REVIEW_EVIDENCE.md#robot-v1-depth-triggered-stop).
The reusable [Depth-guided drive Behavior](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/behaviors/differential-drive/README.md#depth-guided-drive) now owns the decision and routes body velocity through the existing differential Motion Behavior.
It caps nonzero commands at the earlier of the perception and request deadlines, renews a zero target for the configured brake hold, and requires a fresh request after a depth stop.
With a single request still active, the disposable Robot V1 stopped on a 478 mm reading and settled after 17 mm of overrun.
The near barrier passed on the native macOS and managed Linux runtimes, and a barrier moved farther away produced no obstacle stop before the request expired.
See the [mission-owned ground trial](DESIGN_REVIEW_EVIDENCE.md#robot-v1-depth-guided-drive).
The saved Robot V1 combines the Library OAK-D Lite Driver with that Behavior chain and owns its drive and depth qualification Scenarios.
The first two Scenarios passed with seeds 1 and 7 on macOS and managed ARM64 Linux.
The same System produced an offline Jetson candidate with resource requirements for both DDSM115 Drivers on one RS485 bus and OAK capture on a separate USB port.
See the [saved robot evidence](DESIGN_REVIEW_EVIDENCE.md#saved-robot-v1-depth-guided-scenarios).
Provide an admitted physical OAK stream and qualify actual motion, stopping and manipulation on the saved robot in a supervised session.
The [collector shoulder bench](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/collector-shoulder/README.md) uses the existing Joint Position Behavior, the Bench 12 V DC Gearmotor and the Library vacuum tool on a loaded vertical-axis link.
The arm takes its Host and power from the containing System.
See the [Studio result and signed angle measurements](DESIGN_REVIEW_EVIDENCE.md#collector-shoulder).
The [Mobile collector Project](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/README.md) mounts that arm on Robot V1 while preserving the original depth guard.
Its approach Scenario waits for the loaded rover to settle before swinging the cup over a fixed side station.
Native macOS and managed ARM64 Linux trials measured an 18 mm stop overrun, a 0.1 mm horizontal pickup error and a 10.2 mm vertical gap, with no external fixture contact.
Blocked and missing-stop cases withheld the pickup command.
The [native review](DESIGN_REVIEW_EVIDENCE.md#mobile-collector-approach-and-pickup-reach) records the mount inspection, test results and relocated release.
The first complete simulated station cycle used a Scenario to command the actuators.
The 45 mm lift carries the shoulder and tool together, and the receiving tray attaches directly to the chassis.
The existing depth guard renews zero wheel velocity for up to 10 seconds on this System to keep it stationary throughout the transfer.
Native trials measured 35.4 mm of puck lift, 18.6 mm of minimum rim clearance and 133 mm of sideways transfer.
The puck settled in contact with the tray floor after an explicit release, with at most 5.7 mm of chassis drift through pickup and delivery.
See the [manually sequenced transfer trial](DESIGN_REVIEW_EVIDENCE.md#mobile-collector-pickup-and-tray-delivery).

The [onboard Collection Behavior](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/behaviors/collection/behavior.xml) now owns the approach, pickup and delivery sequence after one typed `Start` request on `collect`.
It requires a fresh depth stop within the station travel window and a stationary base before pickup, monitors lift, shoulder and grip feedback during transfer, and confirms delivery from fresh tray floor occupancy after release.
The `collection_status` port reports progress, delivery and specific failures, including faults that require recovery with a potentially held puck.
After a terminal result, `Reset` requires newer grip, tray occupancy and odometry samples before returning to Idle.
The [loaded Abort Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/abort-loaded-pickup.scenario.xml) exercises that workflow in Studio using the public Controller ports.
The [Collect and deliver Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/transfer.scenario.xml) sends one request and independently measures stopping, cup contact, rim clearance, release and settling inside the tray.
All nine assertions passed on native macOS at seeds 1 and 7, and on managed ARM64 Linux at seed 7 from a relocated Project.
The extracted release also passed all nine checks on native macOS at seed 7.
The rover overran the guarded stop by 18 mm, the cup held the puck 18 ms after contact, and the transfer cleared the rim by at least 19.3 mm before the puck settled on the tray floor.
Six native controls verified that a blocked route, unavailable depth, a missing stop and a stop outside the station window withheld pickup, that a displaced puck withheld transfer and release, and that an occupied tray prevented a new collection.
See the [onboard collection evidence](DESIGN_REVIEW_EVIDENCE.md#mobile-collector-onboard-collection).

Complete the physical station guidance, lift and tray sensor Drivers, and measured actuator calibration.
In a supervised session, qualify the physical depth stream, loaded rover stopping and hold, lift, vacuum, tray occupancy and recovery before using the complete collection cycle on the robot.

### Design, Develop and Test iteration

Design Workflow Review 2 makes Scene Assembly an authored Design context and keeps the captured world in Test.
A Scene-only Project and a standalone Scene must support the same rail round trip.
**Edit in Design** opens the current Scene, and **Open in Test** returns to its capture with the Test camera and playback position.
**Open in Design** in Quick View and Run data opens a matching authored occurrence directly from the capture, including a Component nested inside a Scene assembly.
The shortcut uses the authored occurrence identity and refuses a stale occurrence path after replacement or removal.
Leaving Test pauses free simulation and releases held input.
Scenario jobs and supervised hardware retain their respective lifecycle rules.
A new in-context Component shows the other participants as modeling references, and **Finish Component** returns to its Scene as one Undo step.
After a Design edit, **Restart with changes** captures the applied in-memory source while Save persists it independently.
Develop exposes participant software entry points from a Scene.

The [native motor-bench review](DESIGN_REVIEW_EVIDENCE.md#editing-the-motor-bench-between-simulations) covers the standalone Scene authoring round trip and the Project-backed Component-to-Test return.
Scene Design can group selected Component participants into one reusable local assembly in one Undo step.
It preserves the selected poses, source ownership and one Scene anchor.
Connections in the new assembly name their physical body endpoints.
The [motor-bench assembly review](DESIGN_REVIEW_EVIDENCE.md#assembling-the-motor-bench-and-restarting-test) covers grouping the parts, attaching the support to the housing and the wheel to the shaft, and restarting after an in-memory wheel edit.
The [from-scratch native bench review](DESIGN_REVIEW_EVIDENCE.md#building-both-bench-accessories-in-one-studio-session) covers both CAD parts, both attachments and a driving sketch edit across three captures in one standalone Scene.
The [from-scratch Project review](DESIGN_REVIEW_EVIDENCE.md#building-both-bench-accessories-in-a-project) repeats that loop from a motor-only Project, including the direct Test-to-Design action and an unsaved sketch revision.
The focused Project recovery regression covers grouping an unsaved Component.

### Consolidated design review

The consolidated Design Workflow Review supplies the work item IDs below.
Its screenshots predate the unified sweep panel and the default Select mode.
Use the [native review evidence](DESIGN_REVIEW_EVIDENCE.md) for the corresponding current states.
The [CAD toolbar review](DESIGN_REVIEW_EVIDENCE.md#matching-design-and-sketch-toolbars) tracks the shared icon treatment across Solid, Mechanics and Sketch Editing.
The [CAD property and keyboard pass](DESIGN_REVIEW_EVIDENCE.md#cad-property-editing-and-keyboard-checks) covers millimetre entry, Joint draft ownership, feature expression editing and compact footers.

| Items | Current state and remaining work |
| --- | --- |
| UI-01, UI-02, UI-03 | The Design breadcrumb combines the active definition, containing assembly and Project navigation. Sketch Editing uses a compact identity row, one active tool group and Finish Sketch. The Solid toolbar moves whole groups into **More tools** at compact widths. |
| UI-04 to UI-07 | Design uses Assembly Browser and Component Browser by scope, collapses empty groups by default, and uses an unframed viewport prompt for empty definitions. The header uses Read-only when applicable. In a saved Project, the empty System prompt offers existing Components from the Project, the Library, or a file. |
| CAD-01, CAD-02 | Extrude and Revolve use the same operations. Sketch recognizes unbranched, closed path components and strictly enclosed, disjoint cutouts. Create Profile from Paths remains available for choosing an outline explicitly. |
| CAD-03, CAD-09 | Select picks points, lines, arcs, circles, cutout boundaries and closed regions in the viewport. Cmd/Ctrl-click and Shift-click toggle items in the same selection. Delete, Backspace and Palette removal validate the full selection before applying it as one Sketch edit. |
| CAD-04 | Constraints includes Horizontal, Vertical, Coincident, Parallel, Perpendicular and Equal. Select two straight segments to drive the second from the first, or select two circles to share a diameter. Directed line relationships support independently editable endpoints and report conflicts locally. |
| CAD-05 | Geometry-anchored annotations stay visible after deselection. Linear dimensions use extension lines, and arc and circle annotations use radial leaders. Double-click edits the dimension when the geometry supports it. |
| CAD-07, CAD-08 | Drawing previews name the origin, endpoints and exact edge midpoints beside distinct markers. Canvas clicks preserve pending dimension input. The Palette shows the selected vertex, exterior curve, cutout or group. Sketch settings, coordinates, parameters and segment tools have dedicated disclosures. |
| CAD-06 | Rectangle, Circle, Line, Construction Line and Arc accept exact values before placement. The preview updates as values are entered and pending invalid values block placement. The 100 × 60 mm rectangle was drawn, saved and reopened natively. |
| CAD-10, CAD-11 | Sketch Display controls dimensions, constraint symbols, profile fill, grid and geometry snapping. The viewport identifies the active plane, adaptive grid spacing in Project units and snap state. See the [native Sketch Display review](DESIGN_REVIEW_EVIDENCE.md#sketch-display-controls). |
| VP-01, VP-02 | Select is the default. Sketch Editing temporarily collapses and restores each side panel independently. |
| VP-03 | Design defaults to Shaded with Edges. Primitives and the exact CAD/STEP worker supply the boundaries, and View offers Shaded as a second mode. See the [native boundary review](DESIGN_REVIEW_EVIDENCE.md#shaded-cad-boundaries). |
| VP-04 | Sketch placement, Hole, Shell, Fillet, Chamfer and planar Alignment show exact hover cues before accepting a reference. See the [planar-face review](DESIGN_REVIEW_EVIDENCE.md#planar-face-hover-in-sketch-placement), [CAD task review](DESIGN_REVIEW_EVIDENCE.md#reference-hover-in-cad-feature-tasks) and [Alignment review](DESIGN_REVIEW_EVIDENCE.md#reference-hover-in-align-to-plane). |
| VP-06 | Sketch drawing and annotation use Project-unit precision down to 1 µm. Design geometry fields and transform feedback use unit-aware working precision, with exact coordinate values available on focus. See the [native Inspector review](DESIGN_REVIEW_EVIDENCE.md#engineering-precision-in-design-fields). |
| VP-07 | The Solid toolbar keeps one row and moves complete groups into More tools as space shrinks. At the native minimum, Pattern and Mirror share the Repetition group. See the [compact toolbar review](DESIGN_REVIEW_EVIDENCE.md#compact-solid-toolbar-overflow). |
| VP-05 | Component Design and Sketch Editing expose Assembly references directly. Installed parts stay translucent, Sketch Editing fades them further, and long construction guides stay available without driving the opening frame. |
| MECH-01 to MECH-07 | Native review captured independent two-Component planar alignment, rigid STEP motor import and attachment through named Mounts. The [linked STEP plate review](DESIGN_REVIEW_EVIDENCE.md#step-plate-with-linked-cut-and-fillet) exercised a face Sketch, Cut, Fillet, regeneration and manufacturing export. The [Pattern rebuild review](DESIGN_REVIEW_EVIDENCE.md#pattern-rebuild-recovery) rejected spacing that placed a bore beyond the Solid, showed the failed position beside the field and exported exact STEP after correction. Measure a physical print and continue per-feature rebuild failure review. |
| DEV-01 to DEV-03 | Native review captured shared Graph and Table selection, the Behavior Inspector with geometry-linked settings, an external Rust editor handoff, and authored Hardware wiring. |
| TEST-01 and TEST-02 | Native review captured live RGB simulation, a depth preview with its clipping legend, a fitted pinned energy plot and the four passing Scenario checks, with separate Inspector and Results controls. |
| TEST-03 | Studio supports invitation verification, workstation request export, restart recovery during approval, authenticated connection and remembered enrollment. The native LAN discovery check awaits macOS Local Network approval. |
| TEST-04 | Native Studio review on an emulated GPIO Host captured ready, supervised, stop-requested, confirmed-stopped and connection-lost states. Confirm the lifecycle on the physical boards during the supervised hardware session. |
| PROJ-01 to PROJ-02 | Native review captured Welcome, Library search and read-only navigation, the bill of materials and release creation from a passing Scenario. A saved incomplete Project reopened with its authored Component intact. The tested release used fully Project-owned sources. |

### Follow-up design review

The follow-up Design Workflow Review at `ab3d8a1d` accepted the navigation, empty states, default Select, independent Sketch panels, unified sweep operations and automatic regions for the demonstrated cases.
Use the [requested evidence list](DESIGN_REVIEW_EVIDENCE.md#follow-up-evidence-requests) for the next native captures.

| Item | Required outcome and remaining work |
| --- | --- |
| NEW-01 | Interior and exterior geometry share viewport selection, highlights, multi-selection and dependency-aware deletion. Supported interior and exterior dimensions share the viewport editor. Circle and rectangle centers, polygon vertices, and contour vertices and arc control points use the same validated point drag on exterior and interior boundaries. |
| NEW-02 | A new inner boundary becomes a cutout in one eligible unused profile. A linked or ambiguous enclosure keeps the inner profile separate. Studio highlights the innermost region and offers explicit conversion in both directions. The original extrusion reference survives a separate Cut on its own inner profile. |
| NEW-03 | Display shows persistent geometry-anchored dimensions with linear extensions and arc or circle leaders. Solid lines distinguish driving dimensions from dashed measurements, and both use the same editor where available. |
| NEW-04 | Extrude, Revolve, Hole, Fillet, Chamfer, Shell, Pattern and Mirror share a docked Task Panel with fixed confirmation and Cancel actions. Save and Try return after the transaction closes, and Sketch Editing retains Finish Sketch above the viewport. |
| NEW-05 | New Solid is blue. New Join, Cut and Intersect features display the exact material change beside the unchanged local Solids. Fillet and Chamfer highlight the selected stock edges. Revolve keeps the rotation axis visible in a valid preview and marks crossings in red. |
| NEW-06 | The Sketch Palette counts open paths and closed profiles separately. Invalid geometry and conflicting constraints report the reason in the Palette and the draft status in the status bar. |

### Review after the 11 native workflows

The latest Design Workflow Review accepted the interaction model shown in the 11 native workflows and identified the following work for the integrated robot journey.
Keep the established CAD and Workbench interaction model and qualify specific changes in the normal Project workflow.
The next evidence should cover changed behavior, unresolved failure states and the integrated robot journey.

| Work items | Next outcome |
| --- | --- |
| NEW-01, NEW-06, VP-03 | Direct point drags preserve relationships, the Sketch Palette reports geometry status, and Design defaults to Shaded with Edges. |
| MECH-02/03/04 | The per-Solid history uses CAD glyphs, links directly to the source Sketch, and labels suppressed operations. The anchored Inspector keeps the Solid visible at compact widths. A rejected history edit marks the exact failing feature when the worker identifies it, including a downstream feature whose reference became ambiguous. See the [Timeline](DESIGN_REVIEW_EVIDENCE.md#cad-timeline-and-source-sketch-navigation), [history framing](DESIGN_REVIEW_EVIDENCE.md#cad-history-framing-and-recovery) and [downstream failure](DESIGN_REVIEW_EVIDENCE.md#downstream-cad-feature-failure) reviews. |
| MECH-07 | Native Studio imported the STEP stock, added a Sketch-driven Cut and Fillet, rebuilt both after a Sketch edit, and exported exact STEP. An independent reader verified the 14 mm bore, 2 mm fillet and 90 × 44 × 8 mm extents. A separate 3MF audit confirmed a single closed mesh. Measuring a physical print remains open. [Full-window evidence](DESIGN_REVIEW_EVIDENCE.md#step-plate-with-linked-cut-and-fillet) |
| DEV-04 | Dashed, individually selectable Controller public mappings show their exact existing endpoints in the Graph and Inspector. See the [Differential Drive evidence](DESIGN_REVIEW_EVIDENCE.md#controller-public-mappings-follow-up). |
| DEV-05, DEV-07 | Develop shows typed operating settings with readable Rust field labels, units, documentation and defaults after Validate. JSON remains available through the advanced editor. See the [full-window settings evidence](DESIGN_REVIEW_EVIDENCE.md#typed-operating-settings). |
| DEV-06 | After Validate, Develop shows named Rust payloads and expandable fields, types and units for ports, connections and public mappings. See the [native payload review](DESIGN_REVIEW_EVIDENCE.md#develop-payload-contracts). |
| DEV-08 | Develop frames linked Solids in Design and offers viewport picking for cylinder radius, Solid origin distance and named CAD parameter settings. A pick returns to the original draft with Apply and Cancel. See the [native geometry setting review](DESIGN_REVIEW_EVIDENCE.md#design-linked-setting-geometry). |
| DEV-09 | Compact nodes retain titles and show the final port segment if its full name would clip and the segment is unique. Focused port names remain visible at smaller zoom levels. [Native graph review](DESIGN_REVIEW_EVIDENCE.md#develop-graph-layout-and-direction) |
| DEV-10 | Physical interface rows lead with Component names and show the identifier as secondary text. Available ports start the cable editor, connected ports open their existing cable, and shared RS485 ports offer both actions. See the [Develop Hardware review](DESIGN_REVIEW_EVIDENCE.md#develop-hardware-interface-actions). |
| SIM-01 | Parallel RGB ray casting raised the camera bench to 1.86× real time. On Robot V1 with full-resolution simulated streams, per-frame hashing cut measured-drive Scenario time by about 34×. Parallel depth rendering and an analytic camera index brought the paired headless benchmark to 0.91× real time. |
| SIM-02, SIM-03 | The native sensor viewer displays original RGB and depth frames with Fit and 1:1 pixels. The Inspector and viewer identify live, paused and recorded validity. See the [full-window sensor review](DESIGN_REVIEW_EVIDENCE.md#expanded-simulation-sensor-viewer). |
| SIM-04 | Scene and Scenario playback show the elapsed clock and measured speed beside the controls. Scene capture maintenance lives in Run options. A paused restart explains that it will capture the new setup at time zero and stay paused. See the [Robot V1 transport review](DESIGN_REVIEW_EVIDENCE.md#robot-v1-scene-transport-and-setup) and [build recovery evidence](DESIGN_REVIEW_EVIDENCE.md#simulation-transport-and-build-recovery). |
| SIM-05 | Studio previews, grounds, places and saves Robot V1 beside a fixed barrier, then runs the saved Scene with both camera streams. Native Grab qualified press, queue, Step, Resume and release on the complete simulated assembly while keeping the saved Scene unchanged. See the [Scene authoring](DESIGN_REVIEW_EVIDENCE.md#robot-v1-scene-placement-and-free-simulation) and [native Grab replay](DESIGN_REVIEW_EVIDENCE.md#robot-v1-native-grab-replay). |
| SIM-10 | The Scene and Scenario viewports share a cancellable startup overlay with stages reported by the existing preparation workers. Initial tests keep the setup visible, and restart and reset retain the previous capture while the next world initializes. Failed preparation hands off to the existing diagnostics. See the [native startup review](DESIGN_REVIEW_EVIDENCE.md#simulation-startup). |
| HW-01 to HW-04, HW-08 | The pinned strip shows execution authority, the Host countdown and Stop. Connection loss elevates the unknown state and labels cached information. Staged receipts are neutral and execution counts and candidate IDs are disclosed on demand. See the [full-window Hardware Test evidence](DESIGN_REVIEW_EVIDENCE.md#hardware-execution-authority-follow-up). |
| HW-05 to HW-07 | The emulated GPIO bench verified expiry at the resource boundary and reports its environment in Studio. The physical Raspberry Pi bench verified the red heartbeat and button-to-blue LED cycle under supervision. The first Studio enrollment passed against an emulated Host. Broader physical qualification remains open. |
| PROJ-03 | Welcome prioritizes New Project and separates New Standalone and Open Project or File. Find in Folder groups owned files under their Project and adds only checked results to Recents. Native creation, opening and folder discovery passed. See the [full-window Welcome evidence](DESIGN_REVIEW_EVIDENCE.md#welcome-and-project-creation). |
| BOM-01 | The installed Robot V1 bill shows quantified parts, product references and modeled materials, including mixed assignments. The sliced bracket fixture demonstrates separate manufacturing and simulation materials. Native Studio and the JSON and CSV reports were exercised. See the [native BOM review](DESIGN_REVIEW_EVIDENCE.md#robot-v1-bill-of-materials). |
| LIB-01/02 | The Library shows static previews from authored Component and System geometry and groups capabilities, physical characteristics, implementation availability, fidelity and provenance. See the [native Library review](DESIGN_REVIEW_EVIDENCE.md#library-model-previews-and-resource-details). |
| REL-01 to REL-03 | Create Release checks saved source and artifact freshness, distinguishes standalone Builds from passing Scenario evidence, and provides Reveal after export. The ZIP carries the exact pinned Library and SDK closures, linked source files or their exact restoration records, and admitted Jetson Orin Nano and Raspberry Pi 2B hardware candidates. Studio and CLI verified a matching hardware test report against an emulated GPIO Host. See [the full-window review](DESIGN_REVIEW_EVIDENCE.md#hardware-test-evidence-in-a-local-release). |

### December 2 refinement follow-up

The December 2 simulation review prioritizes visible startup from request through the first usable snapshot.
STEP import, CAD regeneration, standalone Simulation builds, Library model previews and release creation now use staged feedback.
For CAD-12, Hole, Fillet, Chamfer, Shell, Pattern, Mirror and CAD history length fields now use Project units for bare input and retain explicit units and parameter expressions.
Native review verified geometry and saved dimensions in both millimetres and metres. [CAD dimension evidence](DESIGN_REVIEW_EVIDENCE.md#cad-dimensions-in-project-units)
In Develop, typed length settings, defaults and range feedback follow the Project display unit, and the advanced JSON editor identifies the canonical Rust unit.
Native review verified the same saved wheel radius in both millimetres and metres. [Develop settings evidence](DESIGN_REVIEW_EVIDENCE.md#develop-settings-in-project-units)
Develop keeps the main command flow forward in cyclic graphs, takes direct paths when intermediate nodes are clear, and shows direction arrows along authored routes (DEV-11/12). [Native graph review](DESIGN_REVIEW_EVIDENCE.md#develop-graph-layout-and-direction)
Develop separates implementation ownership, System-owned settings, Ports and the System validation report (DEV-13/14/15). [Native Inspector review](DESIGN_REVIEW_EVIDENCE.md#develop-inspector-settings-and-validation)
The [Robot V1 wheel geometry review](DESIGN_REVIEW_EVIDENCE.md#robot-v1-and-mobile-collector-wheel-geometry) covers design-linked settings and manual calibration entry for DEV-16.
The simulation viewport now offers **Frame Robot** and **Follow Robot** (SIM-08) for the selected or primary System.
Follow keeps the camera orientation, pan and zoom while tracking a single captured occurrence, even when inspection moves elsewhere.
Runtime Structure lists Components first and groups each assembly's attachments in a collapsed **Connections** row (SIM-11).
Selecting a Joint marker opens the owning group when the selected reference is an attachment.
Failed Scenario checks can open and frame their explicitly referenced Solids in the exact captured case (SIM-09).
Report-only results can show observations recorded at that check's boundary.
The engineering review calls for reusable Components that compose primitive capabilities.
Contact sensors can now measure a named local Solid pair for binary contact or signed force, including inside a System with self-collision disabled.
Button Indicator now composes an authored Linear Joint, passive spring and a plunger-to-pad contact sensor while preserving the typed Button port.
The Scenario uses a general timed Solid force, and free simulation offers Grab on the same plunger.
The emergency-stop proxy and the Controlled Rover intervention example now use the same primitives.
The source, Studio and SDK use ordinary contact sensing and force interactions for these switches.
The typed Button port remains available to Drivers and Behaviors.
The System's **Test → Simulation** landing now defaults to offline ground and offers Project, local and Library Scenes as starting environments.
The temporary arrangement supports viewport positioning, independent read-only participants, ordinary Play and optional **Save as Scenario**.
The selected Scene and its source definitions remain unchanged.
See the [native free simulation review](DESIGN_REVIEW_EVIDENCE.md#scene-first-free-simulation).
The Library's Robot V1 and Mobile collector examples share a single chassis definition and a passive rear swivel caster with separate vertical swivel and wheel axle Joints.
The collector Scenario now measures three-wheel support and chassis tilt while carrying the puck sideways.
The tuned simulation response, centered release target, and finer neutral-ground reference step preserve the existing motion and clearance checks.
See the [three-wheel rover review](DESIGN_REVIEW_EVIDENCE.md#three-wheel-rover-and-loaded-transfer) for the fixture conditions and full-window captures.
The headless CLI Run reports touching and predictive contact pairs for each Solid so a passive mechanical bench can verify tread contact at the final simulation step.
The current collector already owns its mission and uses typed feedback.
The [thin-post review](DESIGN_REVIEW_EVIDENCE.md#thin-obstacles-in-the-monitored-depth-region) qualifies an in-path obstacle and a partly visible obstacle at the boundary of the monitored depth region on Robot V1.
The [loaded Abort review](DESIGN_REVIEW_EVIDENCE.md#mobile-collector-loaded-abort-and-reset) records the refusal of an early Reset and Start, and the return to Idle after a separate Reset.
The [grip loss review](DESIGN_REVIEW_EVIDENCE.md#mobile-collector-grip-loss-under-load) records an induced loss of grip after lift and independent checks for standstill and an empty tray.
Collection-level tests isolate loss of shoulder, lift, odometry and grip feedback during transfer.
The [feedback outage review](DESIGN_REVIEW_EVIDENCE.md#mobile-collector-lift-feedback-outage) interrupts lift measurements during a loaded transfer and verifies that the collector reports the outage, waits after feedback returns and requires an explicit Reset.
Motion and Odometry in both reference rovers now link to the same installed tread measurements.
Measure the effective wheel geometry and qualify camera-driven stopping and loaded recovery on the physical robot.
The DDSM115 Drivers now share the same velocity-only public contract, and the wheel bench uses that contract.
The serial scheduler limits the preceding speed to a shorter replacement deadline and schedules a brake if an accepted replacement loses its transmission window.
A brake reply confirms acknowledgement.
Measure standstill and communication-loss behavior independently on the physical wheel bench.
Keep the current DDSM115 implementation through the first physical checks, then isolate the manufacturer protocol in a trusted adapter while the Host retains resource admission and expiry.
Resolve one supported OAK-D stream configuration for simulation and hardware, then measure calibration, timestamps, depth clipping and RGB/depth synchronization on the physical device.
Depth-guided drive admits straight-forward requests with fresh clear front depth.
It reports separate coverage reasons for reverse and turning, brakes an active drive when either replaces it, and requires a newer request to resume.
The [Forward camera coverage review](DESIGN_REVIEW_EVIDENCE.md#forward-camera-coverage-on-robot-v1) records the managed Robot V1 acceptance run and the results presented in Studio.
Reverse and turning would require qualified coverage for those directions.
Scene solver and time-step comparisons can be authored with the revision-checked `set_scene_physics` CLI edit.
The saved edit and native Studio use the same Scene values.
The CLI can also save a Scene linked by a Scenario through that Scene's package journal, including when the Scene sits outside the Project's declared definition list.
The same revision-checked CLI can reposition a fixed Scene occurrence while preserving its anchor and its local anchor pose.
Treat the depth stop decision, overrun and sustained low speed as separate Scenario checks.
Verify braking after control authority expires independently from a renewed zero-velocity target.
Include a no-request idle control to measure any chassis drift independently of motor demand.
The former box collider for built-in Ground could impart axle torque to a cylindrical tire even on a level frictionless floor.
Built-in Ground now uses a collision plane, and the same battery-backed Robot V1 moved 0.25 mm instead of 65.23 mm during two seconds of no-request idle with all three tires in contact.
The sustained-stop Scenario passed the 500 ms chassis speed, displacement and independent encoder checks at seeds 7, 11 and 13 with a four-second brake hold.
The default 350 ms hold still exceeded the chassis speed limit.
The level-floor Scenario also passed a separate 500 ms window after the drive request and brake hold expired.
The chassis peaked at 4.96 mm/s and moved across 0.126 mm while encoder samples continued and the controller sent no new velocity command.
The retained Actuation view and `studio run observe` show the final interval's inactive targets and zero applied effort.
A separate recovery Scenario removed the near obstacle while the original request was still valid.
Fresh clear depth moved the controller to Awaiting New Request, and the chassis stayed within a 0.088 mm position span over 500 ms.
An explicit replacement request then advanced the chassis 45.2 mm in 560 ms at all three tested seeds.
Another Scenario moves an opaque panel into the simulated camera's minimum range after the chassis starts driving.
Fresh frames continue with no depth returns, and the controller reports Depth Unavailable 30 ms after occlusion at seeds 7, 11 and 13.
All six checks pass at each seed, including a 500 ms interval with 0.064 mm of displacement span while the original request is still valid.
The retained sensor Inspector, expanded camera window and CLI camera capture now report depth coverage alongside frame freshness.
A recovery Scenario also sends a forward request during the period with no depth returns.
When the panel is removed, clear depth returns in 6 ms and the controller reports Awaiting New Request while that request is still valid.
The chassis travels across 0.068 mm during the 500 ms recovery guard and advances 45.1 mm within 554 ms of a subsequent request at all three tested seeds.
Qualify physical stopping and standstill under the robot's actual load and surface conditions.

### Viewport layout prototype

The Design Workflow Review proposes a Design prototype before applying anchored panels to other spatial editors.

| Work items | Prototype and follow-up |
| --- | --- |
| LAYOUT-01, LAYOUT-02 | The application header names the work. The Design context names the editing scope and any distinct definition. The Sketch name and completion actions precede its tools. |
| LAYOUT-03 | CAD commands and spatial tools appear at the top edge of the Design canvas. Sketch uses a single compact icon row, with the tool names and guidance on hover or keyboard focus. |
| LAYOUT-04 to LAYOUT-06 | Sketch Editing, Assembly, Component Design and Scene editing use anchored panels with content-driven heights, bounded scrolling and independent collapse. The captured Scene uses anchored Structure and contextual Quick View. Dedicated editing tasks and run diagnostics retain their docks. |
| LAYOUT-07, LAYOUT-08 | Design and Scene framing use the space between visible panels. Narrow layouts can temporarily hide one panel, switch priority, and restore both as space returns. Native viewport and overlay checks cover desktop and compact layouts in Light and Dark. See [Light Design](DESIGN_REVIEW_EVIDENCE.md#assembly-and-component-design-overlays), [Light Scene](DESIGN_REVIEW_EVIDENCE.md#scene-overlays-and-clear-framing), and the [Component, Sketch, and Dark framing review](DESIGN_REVIEW_EVIDENCE.md#component-tool-tabs-and-sketch-contrast). |

The occurrence Inspector keeps source navigation beside the name at the compact window size, and linked Design identifies its read-only scope next to the mode tabs.
Test marks the active Scene or Scenario independently of keyboard focus.
Sampling fixes route to the capability that owns the setting, and Studio reports unapplied drafts separately from applied source changes. [Native Test and Resources review](DESIGN_REVIEW_EVIDENCE.md#test-targets-timing-and-resource-assignments)
The anchored Browser and Inspector checks cover panel collapse, restore, selection reveal, clear framing and annotation boundaries. [Native occurrence and linked Design review](DESIGN_REVIEW_EVIDENCE.md#occurrence-actions-and-linked-design-context)
The Attachment Inspector uses the same anchored Design panel and preserves clear framing for both endpoint Solids. [Native Attachment and recovery review](DESIGN_REVIEW_EVIDENCE.md#attachment-framing-and-design-drafts)

### Managed application isolation and Section Analysis

The AI Robot Design Workflow adds these requirements to the V1 cutover.
Managed simulation now requires a builder before opening Cargo inputs, and a runtime-only configuration stops with a build-environment error.
The Test readiness menu reports that error directly. [Native readiness review](DESIGN_REVIEW_EVIDENCE.md#managed-build-readiness-in-simulation)
Component Driver checks in Studio and the CLI, including direct Driver workspace checks, now compile in the same offline managed builder as simulation. [Managed Driver check evidence](DESIGN_REVIEW_EVIDENCE.md#managed-driver-checks)
The saved Driver check can be canceled and keeps its previous result outside the Scene Run state.
System validation, Rust port and settings inventory, prospective connection reviews, and CLI Scenario package checks now compile in the managed builder. [Managed System check evidence](DESIGN_REVIEW_EVIDENCE.md#managed-system-validation)
Aggregate physical compilation checks in Develop and the CLI also use the target's managed builder and verify compiler dependencies against the captured sources. [Managed hardware check evidence](DESIGN_REVIEW_EVIDENCE.md#managed-hardware-compilation-checks)
Hardware candidate builds in Studio and the CLI prepare the build environment for the saved System's physical Host on first use.
Physical CLI compilation checks use the same automatic preparation, including checks of independently assigned Component Drivers.
The [first-use hardware review](DESIGN_REVIEW_EVIDENCE.md#first-use-hardware-candidate-build) covers Jetson ARM64 candidate export, compile checking, and desktop cancellation on Apple silicon.
Build, Run and Test select the managed environment from the authored Host.
Studio removes the execution picker and the CLI removes both transport flags.
First-use Play, Scenario tests and CLI simulation Build, Run, and Test prepare the required environment inside the requested operation.
Studio identifies the Play or Run action that starts a required download and shows progress in its preparation view.
The CLI reports the same stages on standard error.
CLI Build, Run and Test now identify the active phase before resolving the saved inputs and report elapsed time through quiet phases.
Their result streams and report files stay usable by scripts. [Terminal progress review](DESIGN_REVIEW_EVIDENCE.md#following-cli-build-run-and-test-progress)
The [powered simulation rehearsal](DESIGN_REVIEW_EVIDENCE.md#powered-simulation-from-a-fresh-project) used a new CLI-created Project and verified clean-profile setup, playback, and Quick View beside Structure on Apple silicon.
Raspberry Pi compile-only export prepares the cross-builder and shared Cargo resolution environment, and Run and Test also prepare the target-compatible runtime.
The [first-use preparation review](DESIGN_REVIEW_EVIDENCE.md#first-use-simulation-preparation) covers a cold Button Indicator environment, compact Scenario cancellation, and CLI Build, Run and Test on Apple silicon.
An incomplete managed installation now enters the same preparation flow as a first run.
Studio verifies the replacement before setting the earlier files aside, and a failed publication restores the earlier installation when its location is available. [Managed environment recovery review](DESIGN_REVIEW_EVIDENCE.md#managed-environment-recovery)
The native and CLI paths passed on the Button Indicator Project. [Managed execution review](DESIGN_REVIEW_EVIDENCE.md#managed-execution-from-build-play-and-test)
Studio tests that compile or execute authored simulation code use the same managed preparation and runtime as the application.
The workstation-native simulation builder and launcher have been removed from the test binary.
A disposable Linux guest now fetches and vendors locked Cargo dependencies.
The offline builder mounts the resulting dependency disk read-only.
The cold native Build, CLI Build, Run and Test, and read-only dependency probe passed on Apple silicon. [Dependency acquisition evidence](DESIGN_REVIEW_EVIDENCE.md#managed-cargo-dependency-acquisition)
Driver workspace discovery, Cargo dependency resolution, locked hardware checks, and lockfile generation now also use managed Linux preparation.
Preparation receives manifests, target names and paths, and an existing lockfile when available.
Studio and the CLI built and ran the Button Indicator workflow with workstation Cargo disabled. [Managed graph resolution evidence](DESIGN_REVIEW_EVIDENCE.md#managed-cargo-graph-resolution)
CLI software contract checks, `system ports`, and Host requirements and verification now prepare the managed builder when the saved source needs it.
Preparation progress goes to standard error and the JSON responses stay on standard output.
The [software validation review](DESIGN_REVIEW_EVIDENCE.md#first-use-software-validation) covers cold CLI installation, compact cancellation, and native validation with the prepared builder.
The [connection check review](DESIGN_REVIEW_EVIDENCE.md#first-use-connection-checks) covers first-use preparation and cancellation in the Inspector, with both compatibility and exact-pair results.
The System Host Inspector displays the authored operating system, CPU architecture and platform, and links to the owning Computing capability in Design.
Component platform edits derive the supported Rust target and use the existing Apply, Save and Undo workflow.
The [Host Inspector review](DESIGN_REVIEW_EVIDENCE.md#authored-host-target-and-build-readiness) covers Jetson compilation, Pi target authoring and compact Dark presentation.
The Scenario runner and CLI check the saved Cargo manifest before preparing the build environment. [Scenario preflight and managed qualification](DESIGN_REVIEW_EVIDENCE.md#scenario-manifest-preflight-and-managed-qualification)
The Scenario model and typed Controller qualification cover powered behavior in managed Linux. [Powered Scenario qualification](DESIGN_REVIEW_EVIDENCE.md#powered-scenario-qualification)
The offscreen Scenario runner now uses the same managed preparation and execution as Studio's viewport and background actions. [Scenario runner and configuration review](DESIGN_REVIEW_EVIDENCE.md#managed-scenario-runner-and-test-configuration)
The Scenario compiler and launcher use managed Linux throughout, and the powered catalog and worker qualification use Studio's Free Play execution path. [Free Play and catalog review](DESIGN_REVIEW_EVIDENCE.md#managed-free-play-and-catalog-qualification)
The full managed cutover regression passed all 42 cases before the shared builder follow-up.
Standalone System Builds and the Driver configuration qualification follow the managed execution path.
Build Output prioritizes **Open Code…** when it can map a compiler diagnostic to an editable package and keeps the previous successful application visible. [Managed System Build and Driver review](DESIGN_REVIEW_EVIDENCE.md#managed-system-build-and-driver-qualification)
Scene restart recovery uses the same editable source mapping and confirms when the previous paused capture is retained. [Paused Run recovery review](DESIGN_REVIEW_EVIDENCE.md#paused-run-recovery)
The powered model and captured Inspector fixtures use managed Linux for authored Drivers and programs.
When a Scene has a retained simulation, compact Build Output identifies the Scene in the dialog header and fits one Host's build profile, Rust target and application size above Close. [Controlled Rover capture review](DESIGN_REVIEW_EVIDENCE.md#controlled-rover-capture-in-managed-linux)
Design has **Color by Component** and an Appearance editor with a saved color override for Solids that reference GLB or STEP. [Component colors](DESIGN_REVIEW_EVIDENCE.md#color-by-component) [Imported Solid appearance](DESIGN_REVIEW_EVIDENCE.md#imported-solid-appearance)
The [CLI appearance edit](WORKBENCH.md#inspect-an-open-studio-session) sets authored surface colors, overrides imported RGB, and restores imported colors in both grouped and single-definition transactions.
Solid inspection returns the appearance record used by the edit.
**View → Section Analysis** now cuts the Design viewport through a Component or System.
It supports XY, XZ, YZ and exact planar faces, an offset field, a draggable handle, **Flip**, and amber caps that preserve bore openings.
The CLI can render the same section contours from a saved design using a principal plane or exact planar Solid face, a signed offset, and the selected side.
The independent camera fits the visible cut geometry, and the face report carries its resolved point and normal in the root frame.
Studio and the CLI start through the model when the selected origin plane would miss it. [Motor section review](DESIGN_REVIEW_EVIDENCE.md#motor-section-from-the-cli)
The native Component and System checks, source and export comparison, and focused simulation checks are recorded in the [Section Analysis evidence](DESIGN_REVIEW_EVIDENCE.md#section-analysis).
The imported Robot V1 review exercised compact Dark appearance, handle dragging, exact offsets and the selected Flip state. [Dark Section Analysis evidence](DESIGN_REVIEW_EVIDENCE.md#dark-mode-section-analysis-on-robot-v1)
Virtual Linux, Jetson Orin and Raspberry Pi 2B use the same managed ARM64 builder base on Apple silicon.
The Pi compiler and Rust standard library install into a derived image offline, and the pinned ARM32 sysroot stays read-only.
The Apple silicon qualification covered all three build targets, a compile-only Pi export, a runnable Pi simulation and cancellation in Studio. [Shared builder and Raspberry Pi setup](DESIGN_REVIEW_EVIDENCE.md#shared-builder-and-raspberry-pi-setup)

| Priority | Work remaining |
| --- | --- |
| P0 | Repeat the isolation probes for each additional supported workstation backend. |

### Latest design review follow-up

The Design Workflow Review accepted the demonstrated Sketch, mechanical, simulation startup and Project journeys, and narrowed the next design work to the items below.

| Work items | Current direction |
| --- | --- |
| UI-NEW-01 to UI-NEW-03 | Sketch uses a 40-point toolbar with 32-point tool targets and accessible names. Solid and Mechanics share the Component Design context row. The anchored Assembly, Component and Scene panels use responsive framing. The native [Component and Sketch review](DESIGN_REVIEW_EVIDENCE.md#component-tool-tabs-and-sketch-contrast) covers desktop and minimum sizes in both themes. The [Inspector follow-up](DESIGN_REVIEW_EVIDENCE.md#design-inspector-selection-framing) verifies the plate and Robot V1 chassis stay visible while the Inspector is open. |
| CAD-NEW-01 | Direct point drags resolve line relationships before accepting a move, preserve expression-controlled coordinates and reject invalid geometry with an explanation. See the [native vertex review](DESIGN_REVIEW_EVIDENCE.md#constraint-preserving-sketch-dragging) and [center drag review](DESIGN_REVIEW_EVIDENCE.md#moving-sketch-boundaries-by-their-centers). |
| CAD-NEW-02 | The Sketch Palette shows open paths and closed profiles separately. Invalid geometry and conflicting constraints give a reason at the top of the Palette, and Finish Sketch uses the same draft validation. See the [native Sketch status review](DESIGN_REVIEW_EVIDENCE.md#sketch-geometry-status). |
| CAD-NEW-03 | Shaded with Edges is the Design default. Sketch placement, CAD feature tasks and planar Alignment show exact reference preselection. Design highlights the available display edges of a selected Solid or occurrence while retaining its authored colors. Shared Design fields use engineering display precision and preserve exact input. See the [native selection review](DESIGN_REVIEW_EVIDENCE.md#selected-geometry-and-authored-appearance). |
| CAD-NEW-04 | Rectangle, Circle, Line, Construction and both Arc steps share viewport-anchored exact input. Tab or Dimension opens the fields at the current drawing point, with pointer preview and inline validation. See the [native Sketch review](DESIGN_REVIEW_EVIDENCE.md#exact-input-beside-the-sketch-drawing-point). |
| DEV-NEW-01 | Selecting a route emphasizes its line, endpoint nodes and port names at fitted zoom. Unrelated connections stay visible for context. See the [native Develop review](DESIGN_REVIEW_EVIDENCE.md#route-focus-and-read-only-develop). |
| DEV-NEW-02 | Software and Hardware show **Read-only** for immutable Library Systems and keep authored routes, Host details and wiring available for inspection. See the [native Develop review](DESIGN_REVIEW_EVIDENCE.md#route-focus-and-read-only-develop). |
| SIM-NEW-01 | STEP and GLB import report the file and preparation stage with a cancel action before placement. Exact CAD previews and rebuilds show the current stage, and multi-Solid rebuilds identify the Solid in progress. Develop shows the standalone Simulation build stage in the status bar and Build Output. The Library reports preview preparation inside the thumbnail while browsing stays available. Create Release shows the active review or export step alongside the release name and selected artifacts. See the native reviews for [STEP](DESIGN_REVIEW_EVIDENCE.md#step-import-preparation), [CAD](DESIGN_REVIEW_EVIDENCE.md#cad-preview-and-rebuild-progress), [compilation](DESIGN_REVIEW_EVIDENCE.md#simulation-compilation-progress), the [Library](DESIGN_REVIEW_EVIDENCE.md#library-thumbnail-preparation) and [release creation](DESIGN_REVIEW_EVIDENCE.md#release-creation-progress). |
| SIM-NEW-02 | The Simulation viewport names the selected and hovered participants by default. **View → Show All Names** exposes the other visible participants without affecting playback. See the [native simulation review](DESIGN_REVIEW_EVIDENCE.md#simulation-names-and-test-context). |
| SIM-NEW-03 | Test separates the Scenario, linked Scene and System roles from the Project header. It uses role-only labels when the name already appears above and preserves the subject occurrence in Structure. See the [native simulation review](DESIGN_REVIEW_EVIDENCE.md#simulation-names-and-test-context). |
| Simulation entry | Design explains what an empty System needs and how to connect loose parts before enabling **Open Simulation**. A live CLI connection enables the action and Undo restores the previous readiness state. The **Simulation preview** opens stopped with Play, Return to source and Save as Scenario available. Startup preserves deferred model framing through the save and the arrival of geometry. Unchanged prepared geometry carries between Design and the temporary preview. A Scene can prepare additional geometry while its subject stays visible. Quick View omits the repeated subject title when it matches the Project header. [Native simulation entry review](DESIGN_REVIEW_EVIDENCE.md#opening-a-simulation-preview-from-design) [CLI authoring and simulation rehearsal](DESIGN_REVIEW_EVIDENCE.md#cli-authoring-and-simulation-handoff) [Motor simulation framing](DESIGN_REVIEW_EVIDENCE.md#framing-a-simulation-while-geometry-loads) |
| HW-NEW-01 | Rust Command inputs declare one-shot or continuous delivery. The Development Host uses that declaration, and Studio displays it for the selected input. Both modes were exercised in [Studio and CLI on emulated GPIO](DESIGN_REVIEW_EVIDENCE.md#command-delivery-from-the-controller-contract). |
| HW-NEW-02 | Studio identifies an emulated Host and offers local discovery with an explicit authenticated connection. Native Studio verified the Host fingerprint, exported a workstation request and connected after explicit approval on the Linux guest. The CLI and live trust probe verified the advertisement and identity check. The packaged macOS discovery review awaits Local Network approval. See [Local discovery](DESIGN_REVIEW_EVIDENCE.md#local-development-host-discovery) and [Studio enrollment](DESIGN_REVIEW_EVIDENCE.md#first-development-host-enrollment-in-studio). |
| QA-NEW-01 | The Console coexistence and playback alignment checks pass on the current checkout. The restart and Scenario setup checks now use the composed switch's authored label. |

## Prior engineering evidence

These observations show which underlying paths worked in earlier implementations.

- Robot V1 motor routing, full-resolution camera, and light-panel Scenarios matched across native macOS Hosts and managed Ubuntu VMs at seed 7, with seven assertions and six camera transfers without drops.
- Before adoption of the single-snapshot model, the CLI verified exact local Library tags and commits offline and preserved authored checksums.
- Studio and CLI exercised two distinct checkouts with the same UID, concurrent edit rejection on a stale revision, and one Undo transaction for an accepted live batch.
- The live Run CLI exercised start, pause, step, reset, resume and stop against two macOS sessions, and concurrent Step requests advanced exactly one 2 ms tick.
- Saved and live Studio viewport captures matched for an independently framed STEP assembly with an attachment fit overlay, and cancellation wrote no partial capture.
- A paused Run exported 1920 × 1080 RGB and 64 × 40 depth from one sample without advancing logical time.
- Native Studio ran the current cube Scenario, reported three successful assertions, and explicitly exported the report with its candidate identity.
