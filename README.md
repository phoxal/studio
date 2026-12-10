# Phoxal Studio

Design and assemble Systems, connect Rust software, simulate behavior, and run repeatable tests in one desktop application.
The included `phoxal-studio` CLI uses the same authored Projects, Scenes, and Scenarios.

## Open a document

Use [Phoxal Studio downloads](https://studio.phoxal.com/download/) for published Apple silicon macOS builds.
Studio is currently in V1 alpha development.
Clone [Phoxal Examples](https://github.com/phoxal/examples) and choose **Open Document**.
Open `robotics/controlled-rover/system.xml` to explore a System or `getting-started/scenario-basics/scenario.xml` to run a repeatable test.
Home keeps recent documents and opens each definition in its own tab.
Home stays fixed while the document tabs scroll.
Use the close button inside a tab to close that document.
The icons in the left activity rail change with the document type.
Hover over an icon to see its activity name.
The docked browser lists the current activity’s contents, and the tools sit above the viewport.
Drag the browser divider to resize it, or collapse the browser for more drawing space.
Use the disk icon next to Undo and Redo, or press **Command-S** on macOS, to save the document or named Scenario on screen.
The amber dot marks applied changes that still need to be saved.
On macOS, the native **File** menu also offers document commands.
Click a unit in the status bar to open the settings that control it.
Open **Settings** from Home or press **Command-,** on macOS to change Studio preferences across documents.
Use the sidebar for appearance, navigation, Sketch and transform snapping, external editors, build output, simulation overlays, diagnostics, and new work locations.
**Apply** saves changes and keeps Settings open, **OK** saves and closes, and **Cancel** discards changes made since the last Apply.
**Restore Defaults** can reset the selected page or the full Settings draft.

Choose **Simulate** from a Component or System to open Quick simulation in its tab.
Use the caret in the tab to choose a local Scenario, a Project Scenario that includes this definition, or Quick simulation.
Use **Save as Scenario…** to keep a Quick simulation setup for reuse.
Open a standalone Scenario from Home, or use **Use in new Scenario** from a Scene to start with that environment.
Use **Setup** to choose an environment, place participants, and add an optional Rust test program.
To move a participant, choose **Move**, select the participant in the browser or viewport, and drag a handle or enter an exact position.
Choose **Apply** to keep the new starting pose.
Choosing another tool, activity, document tab, or Home cancels an unapplied Move.
Choose **Play** to interact with the simulation, or **Run Test** to execute the assertions in the Rust program.
A Scenario keeps its own participant placements and overrides for its linked Scene.
A new Scenario uses default ground until you choose a Scene.
Scenarios created from Home use `~/phoxal/scenarios` as the default save location.
In Play, **Controller** shows the selected System or Component's Rust commands, state, and events.
Use **View → Joint markers** and **View → Capability markers** to select simulation details in the **Simulation Inspector**.
Simulation settings apply immediately and survive a playback reset.
**Reset to defaults** restores the selected model's authored values.
Direct simulation commands, such as illuminating an LED or driving an actuator, act on the simulated capability while held.
Open **Hardware** to test a saved System on an authorized Development Host.
A Component can choose a bench System that references it and supplies the Host and device configuration.

The first managed run may prepare an isolated Linux environment.
Progress and failures appear in the startup view and Build Output.
Later runs reuse the prepared environment.

## Edit Rust in Studio

Create a Behavior from Home to start with a Rust package and its source editor.
In a System’s Develop graph, double-click a Behavior or Driver to open its owning document.
In a System, choose **Develop → Add Controller** to create its Rust package and start editing in the System tab.
Use **Composition** to return to the graph, and double-click the Controller to reopen its code.
Save the System to keep its Controller attachment.
Select the Controller in **Develop** and choose **Discover ports** to load its Rust contracts.
Choose **Connect** beside an output and select a compatible Behavior input or Component Driver input.
After connecting, **Save and test in simulation** opens the saved wiring in the System tab.
Press **Play** and use the **Controller** panel to send a public command and observe State or Events.
For repeatable assertions, choose a saved Scenario and select **Run Test…** in Setup.
Use **Open Code** on a Component to edit its Driver.
In Scenario Setup, select **Test program** to edit the optional Rust assertions.

The document browser lists source files and Cargo manifests, including the Driver’s shared API, hardware, and simulation packages.
Use **New Rust file** to create a module file in an existing source directory.
Declare the module in Rust to include it in the crate.
Select a port, setting, payload, or callback in the browser to jump to its declaration in the current file.
Use **Find in file** or **Command-F** to search the open buffer, then select **Replace** to replace all matches.
Open a Cargo manifest to browse its declared dependencies and jump to their entries.
Source tabs retain edits while you switch files and documents.
Save writes the document’s applied XML and Rust changes together.
Studio reloads clean files after an external edit and keeps conflicting drafts available for review.

The **Code** menu offers completion (**Ctrl-Space**), go to definition (**F12**), find references (**Shift-F12**), and format file (**Command-Option-L**).
Suggestions appear beside the caret as you type.
Select a suggestion with the arrow keys and press Return or Tab to insert it.
Analysis uses unsaved Rust buffers, and formatting leaves the result in the document for review and Save.
Studio supplies rust-analyzer, rustfmt, and the standard-library source in its managed Linux VM.
Progress, reference locations, and issues appear in the upper-right of the code area.
Dismiss an issue after reviewing it.

**Check** runs the saved definition through the same managed Rust checks as `phoxal-studio check`.
Compiler diagnostics link to the source when the compiler identifies a file in the open package.
Choose **External editor** to open the saved package in your configured application.

## Design in the viewport

In Component Design, select a Sketch profile in the viewport and choose **Extrude** or **Revolve** from the Create group above the viewport.
Drag the handle or enter an exact distance or angle beside the geometry.
Use the tool options to choose direction, symmetry, Boolean operation, and target Solid where applicable.
Use the tool’s confirmation to apply the validated result.
Press Escape to cancel the task.

Pick a face for a Hole, edges for a Fillet or Chamfer, and an opening for Shell.
Adjust the feature's primary dimension in the viewport and use its options for the remaining references and settings.
Select a feature in the CAD Timeline to create a Pattern, then set the direction, spacing, and quantity in the viewport.
To revise a feature, use its edit action in the Timeline, such as **Edit Sweep…**, to open the existing values in the same viewport controls.
Use **Edit Sketch** to change the source profile.
Studio names unnamed new bodies **Solid 1**, **Solid 2**, and so on within each Component.
The Timeline shows operation names separately, and later features preserve the Solid's name.

| Area | Responsibility |
| --- | --- |
| Browser | Select Solids, Sketches, occurrences, and relationships in their owning definition |
| Toolbar | Start authoring tools and choose viewport modes |
| Viewport | Pick geometry and physical references, edit modeling dimensions, and review the candidate |
| Inspector | Read entity properties and references and edit authored settings |
| CAD Timeline | Navigate feature history, edit a feature, or open its source Sketch |
| Context menu | Act on a selected object, including rename, remove, and source actions |

For assembly work, **Align** moves parts while preserving their existing connections.
**Attach** creates a rigid relationship with the reviewed placement.
Joint and Mount tasks keep changes to anchors and orientation in the draft until you apply the task.

## Use the CLI

The packaged CLI lives at `Phoxal.app/Contents/MacOS/phoxal-studio`.
Use `phoxal-studio --help` and command-specific help for flags and input formats.
Run these commands from an Examples checkout with `phoxal-studio` on your path.

~~~sh
phoxal-studio project fetch robotics/robot-v1/project.xml
phoxal-studio project validate robotics/robot-v1/project.xml
phoxal-studio run perception/native-camera/scene.xml --steps 17
phoxal-studio test getting-started/scenario-basics/scenario.xml --seed 7,11 --report settle.json
~~~

Use `phoxal-studio run component.xml --steps 40` or `phoxal-studio run system.xml --steps 40` to preview a saved definition on default ground.
Build, Run, and Test resolve the environment from the authored Host.
Simulation evidence applies to the modeled world.
Verify actual hardware separately through authorized physical development tests.

## Source and execution

| Definition | Owns |
| --- | --- |
| Project | Distribution manifest, declared definitions, and pinned Library dependencies for packaged releases |
| Component | Reusable physical geometry or assembly, capabilities, and optional Driver |
| System | Component occurrences, typed software and physical connections, and its selected Host |
| Scene | Environment, placement, and named Frames |
| Scenario | Environment reference, participant setup, optional Rust test program, interventions, and assertions |

Authored XML definitions use `schema="1"`.
An integrated Component's optional Driver lives at `driver/Cargo.toml` next to `component.xml`.
Choose **Open Code** in Develop to edit the Driver, or use **Open in CAD** for geometry where supported.
Author programs with the [Phoxal Rust SDK](https://github.com/phoxal/phoxal), whose exact revision is pinned in [Cargo.toml](Cargo.toml).
Studio generates source bindings in its build cache.

A Run captures validated source and steps on a logical clock.
Reset starts fresh execution from the retained capture.
Restart prepares current source and preserves the previous capture if preparation fails.
Scenario results show assertions, bounded diagnostics, and candidate identity and can be exported as JSON.

## Build from source

From the repository root, use the Rust toolchain selected in [CI](.github/workflows/ci.yml).

~~~sh
cargo fetch --locked
cargo run --release --locked --offline
cargo run --release --locked -- library fetch
~~~

The application lives in [studio/](studio/) and builds one binary, `phoxal-studio`.
[crates/project](crates/project/) owns source sessions and recovery, [crates/geometry](crates/geometry/) mechanical geometry, [crates/tooling](crates/tooling/) source resolution and binding preparation, and [crates/runtime](crates/runtime/) managed execution and supervision.
[crates/host](crates/host/) contains Development Host tooling.

### Viewport modeling implementation

[CAD canvas controls](studio/src/construction/cad_canvas.rs) share anchored numeric entry, viewport handles, and candidate feedback.
[Sweep controls](studio/src/construction/sketch/sweep_canvas.rs) expose Extrude and Revolve through their common create and Timeline edit workflow.
[Feature editing](studio/src/construction/cad_edit.rs) preserves the operation and its references when opening an existing feature.
Typing and dragging update the same draft dimension.
The exact CAD worker rebuilds the latest candidate asynchronously and the task admits only a result that still matches the draft.
Failed rebuilds identify a feature or reference when the worker reports one and leave the last applied geometry available.
Successful application writes the operation and its dependent geometry in one Undo step.
[Spatial controls](studio/src/workbench/spatial.rs) share handle drawing and hit detection across part placement and assembly frame editing.

### Build the macOS package

Use Apple silicon macOS with the Xcode command-line tools, CMake, Ninja, jq, and the `aarch64-unknown-linux-musl` Rust target.
Set `STUDIO_TAG` to the tag matching the Studio package version.
Use the snapshot selected in [the Library release pin](.github/library-release.env).

~~~sh
. .github/library-release.env
sh scripts/bundle.sh "$LIBRARY_TAG" "$LIBRARY_COMMIT"
sh scripts/check-macos-bundle.sh target/release/Phoxal.app "$STUDIO_TAG" "$LIBRARY_TAG" "$LIBRARY_COMMIT"
~~~

The bundle includes the pinned Library and SDK, CAD worker and Open Cascade libraries, and managed Linux preparation tools.
For native CAD work from a Cargo build, set `PHOXAL_STEP_IMPORTER` to the bundled `Phoxal.app/Contents/MacOS/phoxal-step-import` and keep its companion Frameworks directory in place.
[The release workflow](.github/workflows/release.yml) validates the archive and prepares a draft GitHub Release.
Qualify first launch, native CAD, and a managed Scenario on the extracted candidate before publishing.
Studio and its CLI ship together through GitHub Releases.
The first-party Cargo packages have registry publication disabled.

### Verify changes

~~~sh
cargo fmt --all -- --check
cargo test --locked --workspace -- --test-threads=1
cargo clippy --locked --workspace --all-targets -- -D warnings
~~~

[CI](.github/workflows/ci.yml) installs the pinned Library and Examples and provisions the test inputs needed by the full suite.
Keep unit tests with their implementation and drive black-box integration tests through the public binary.
For user-facing changes, exercise the affected workflow in the native app or CLI, including failure and recovery.
Use Computer Use for the native app and review layouts at normal and minimum window sizes.
For a batch of interface changes, `cargo test --locked --workspace --no-run --timings` builds the test targets and the desktop executable used by the CLI tests.
With Cargo's default target directory, reuse `target/debug/phoxal-studio` in the disposable native review bundle for the whole batch.
Run the workspace tests and the applicable exact CAD checks from that build while reviewing the app.
Build the native CAD worker when its source changes and keep its matching Frameworks directory beside it.
Close the review instance after verifying the workflow.
Record simulation, native interface, and physical evidence against the environment where each ran.

## License

[GNU Affero General Public License, version 3](LICENSE).
The bundled SDK, Library, and third-party assets carry their respective licenses.
