# Phoxal Studio

We are redesigning Studio around teaching robots in simulation and checking how well they work independently.
The instructions below describe the current alpha, where you can assemble Systems, connect Rust software, simulate behavior, and run repeatable tests.
The included `phoxal-studio` CLI uses the same authored Projects, Scenes, and Scenarios.

## Open a document

Use [Phoxal Studio downloads](https://studio.phoxal.com/download/) for published Apple silicon macOS builds.
Studio is currently in V1 alpha development.
Clone [Phoxal Examples](https://github.com/phoxal/examples) and choose **Open Document**.
Open `robotics/controlled-rover/system.xml` to explore a System or `getting-started/scenario-basics/scenario.xml` to run a repeatable test.
Home keeps recent documents and opens each definition in its own tab.
Home stays fixed while the document tabs scroll.
Use the close button inside a tab to close that document.
The Back and Forward arrows beside Home retrace document and activity changes.
Closing a document removes its visits from history.
In **Project**, click a definition to inspect its location, then use **+ Tab** or double-click to open it.
If the definition is already open, **→ Tab** returns to its current view.
A filename distinguishes documents of the same type with identical names.
Click a collection name to inspect its contents and use its chevron to expand or collapse the list.
The **+** in **Project** creates a reusable definition.
The **+** in the **Browser** works on the current document.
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
The viewport marks the built-in ground with 20 cm checkerboard squares for judging distance and motion.
The pattern does not change physical contact or simulated sensor data.
Scenarios created from Home use `~/phoxal/scenarios` as the default save location.
In **Simulate** and **HW Test**, use the Browser to inspect public Controller inputs, state and events.
The floating **Controller** lists commands declared by the selected System, using the same port names, types and units in both modes.
A System without public commands has no command panel.
Drag the header to move it, resize from the lower right, or collapse it independently of **Robot data**.
Choose **Off** or **On** to apply a discrete boolean immediately.
For a command with one boolean and additional fields, complete the fields first, then choose the switch value.
The switch highlights the requested value.
Read the published state or events in **Robot data** to see how the System responded.
Use **Run** for a command without a payload and **Apply** for other discrete payloads.
For Controllers with several inputs, choose **Inputs** to show several commands together or hide a command with its × button.
Studio remembers the visible input names for this Controller.
Command fields and history are local to the session.
Select an input or its **History** button to inspect staged commands.
Staging confirms acceptance for delivery, not execution by the robot.
Continuous commands renew only while held.
Release the control to stop renewing it.
Simulation timestamps use simulation time and hardware command receipts use local elapsed supervision time.

In **Simulate** and **HW Test**, choose **Views** to add or hide panels.
Drag a panel title onto another panel to swap them, or drop it near an edge to split that space.
Drag the divider to resize the views.
Double-click a title to maximize or restore a view.
Open charts, camera feeds or Robot data in separate windows and close them to dock them again.
Studio remembers the layout separately for each document and target.
Use **Layout** to balance panels or restore the defaults.
Use **Controller** to show the floating command panel over any layout.
With three or more views it starts hidden so you can see your plots.

In the simulation, **3D view** is optional.
You can keep it small beside multiple plots or hide it.
Choose a signal from **Views** or use **Add to Plot…** in the object inspector.
Drag within a chart to pan, use the arrows to step through samples, and use **+** and **−** to change the time span.
**Follow** tracks the current time and **All** fits the available history.

Scrub the bottom timeline to inspect recent simulation frames without changing the running world.
Use **Events** to jump to recorded actions and messages.
Replay catches up at twice the running speed or plays a paused recording at normal speed.
Robot inputs, grabs and simulation overrides are unavailable until you return to the latest frame.
The rolling recording retains up to 30 seconds or 900 observations, with an estimated 128 MiB budget.
Large images shorten that interval.
Select a body in the viewport for **Simulation only** controls.
If it has several controls, select the one you want before issuing a direct command.
Use **Truth** for simulated joint speeds, **Joints** for physical frames, **Contacts** for contact points and normals, and **Rays** for fresh range scans projected from the current sensor pose.
Use **View → Capability markers** for individual sensors and actuators.
Simulation settings apply immediately and survive a playback reset.
**Reset to defaults** restores the selected model's authored values.
Direct simulation commands, such as illuminating an LED or driving an actuator, act on the simulated capability while held.
Choose **HW Test** on the activity rail to test a saved System on an authorized Development Host.
Hardware inspection shows Controller feedback.
The current Host interface supplies neither a live 3D pose nor a camera stream.
Use **Test setup** to review the connection and **Inspect robot** to return to the Controller.
A Component can choose a bench System that references it and supplies the Host and device configuration.

The first managed run may prepare an isolated Linux environment.
Progress and failures appear in the startup view and Build Output.
Later runs reuse the prepared environment.

## Develop a System

Choose **Develop** on the left rail.
Use **Software** to view the same connections as a **Graph** or **Table**.
Choose **Hardware** to configure the Host, inspect resources, and connect physical interfaces.
Changing views keeps the Browser and Inspector in place without starting a simulation or a device test.

Tabs use a blue System icon, an orange Component cube, a purple Behavior file, a green Scene globe and a pink Scenario flask.
The active tab has an underline, and each tab includes the document type as text.
Click an item in the Browser or graph to inspect it.
Beside a Behavior or Driver, **+ Tab** opens its source in a new document and **→ Tab** returns to the document already open.
The Inspector spells these actions out as **Open in new tab** and **Go to tab**.
Double-click a Behavior or Driver to open its source or resume its existing tab.
Selecting something from another view keeps the viewport in place.
Use **Show Hardware** or **Show Software** in the Inspector to switch views while keeping the selection.
Return to the System tab to resume the previous view and selection, or choose **Go to tab** under **Used by** in the source Inspector.
The Browser and the docked Inspector share their preferred widths and visibility across documents.
Use **Search Browser** to filter the current list and press Escape in the search field to clear the filter.
Drag the inner edge of either side panel to resize it, or hide it and use the matching toolbar button to bring it back.

## Edit Rust in Studio

Create a Behavior from Home to start with a Rust package and its source editor.
In a Project, use **+** beside **Behaviors** in the Project panel to create a reusable definition and open its source.
To add a Behavior to a System, choose **Develop** and click **+** beside **Behaviors** in the Browser.
Choose **Create Behavior…** to create and attach a package, **From Project…** to reuse a definition, or **From Library…** to use a Library Behavior.
Standalone Systems offer **From File…** for existing packages.
**Create and Save** creates the Behavior package and saves applied System changes.
When you add an existing Project Behavior, save the System to keep its reference.
Selecting **Behaviors** shows the instances and the same **Add Behavior** menu in the Inspector.
With the Browser hidden, **Add Behavior** is also available on the Software toolbar.
Drivers come from the Components you place in **Assemble**.
Select **Drivers** to inspect them.
In a System, choose **Develop → Add Controller**, then **Create Controller** to write its Rust package and start editing in the System tab.
Choose **Software**, **Hardware**, or **Controller code** at the start of the viewport toolbar to switch views.
Double-click the Controller to reopen its code.
Save the System to keep its Controller attachment.
Select the Controller in **Develop** and choose **Discover ports** to load its Rust contracts.
Choose **Connect** beside an output and select a compatible Behavior input or Component Driver input.
After connecting, **Save and test in simulation** opens the saved wiring in the System tab.
Press **Play** to use public commands in **Controller** and inspect State or Events in **Robot data**.
For repeatable assertions, choose a saved Scenario and select **Run Test…** in Setup.
Use **Open Code** on a Component to edit its Driver.
Switch between **Driver** and **Source** in Component Develop, or **Scene setup** and **Test code** in a Scenario with a Rust test.

The Browser lists source files and Cargo manifests, including the Driver’s shared API, hardware, and simulation packages.
Behavior documents use the full width for the Browser, editor, and Inspector because they have only one activity.
Use **New Rust file** to create a module file in an existing source directory.
Declare the module in Rust to include it in the crate.
Select a payload or callback in the Browser or a port or setting in the Inspector to jump to its declaration in the current file.
Controller declarations appear together in the System Browser.
Use **Find in file** or **Command-F** to search the open buffer, then select **Replace** to replace all matches.
Open a Cargo manifest to browse its declared dependencies and jump to their entries.
Use **Manage dependencies** in the Browser to add a registry dependency or select one to update or remove.
Changing a version preserves features, aliases, optional flags and comments in simple, inline and table declarations.
Edit path, Git and inherited dependencies directly in the manifest.
The **SDK guide** describes the current package type.
The Inspector shows instance overrides, the last validated contract when available and recent captured activity for matching occurrences in other open simulations.
The **+** beside a file group starts a new Rust file in that package.
**Create file** writes an empty file to disk immediately.
Source tabs retain edits while you switch files and documents.
Save writes the document’s applied XML and Rust changes together.
Studio reloads clean files after an external edit and keeps conflicting drafts available for review.

The **Code** menu offers completion (**Ctrl-Space**), go to definition (**F12**), find references (**Shift-F12**), and format file (**Command-Option-L**).
Suggestions appear beside the caret as you type.
Select a suggestion with the arrow keys and press Return or Tab to insert it.
Analysis uses unsaved Rust buffers, and formatting leaves the result in the document for review and Save.
Studio supplies rust-analyzer, rustfmt, and the standard-library source in its managed Linux VM.
Progress, reference locations, and issues appear in the upper-right of the code area.
Hover over an underlined compiler diagnostic or click its line number to go to the reported column.
Editing the source hides outdated markers.
Dismiss an issue after reviewing it.

**Check** runs the saved definition through the same managed Rust checks as `phoxal-studio check`.
Compiler diagnostics link to the source when the compiler identifies a file in the open package.
Choose **External editor** to open the saved package in your configured application.

## Assembly and design in the viewport

In a System, choose **Assemble** to place and connect Components.
In a Component, choose **Design** to edit the part itself.

Choose **Component** in an assembly to create one or place one from a Project, Library or file.
Drag the handles or enter exact values, then choose **Place Component**.
The first physical Component provides the base of an empty assembly.
Later Components with a primary body move with that base by default.
A rigid offset can span empty space without adding a collider, and joints inside the Component retain their motion.
Move the placed part to adjust its offset or move the base to carry the assembly.
Clear **Move with** before placing to leave a part independent for a different connection.
Use **Connections** to join two bodies at their current positions or align two surfaces.
Connect a motor housing to the chassis and its rotating shaft to the wheel so the joint stays free.
Scene participants remain independent.

Several instances can share one Component definition.
To edit just one, select it and choose **Use Separate Copy…**.
Review the destination and any sources that will stay linked, then choose **Create and use copy**.
Studio switches the selected instance to the copy and leaves the others on the original.
Undo switches the instance back and keeps the copied files.

Drag a floating panel by its header or resize it in both directions from the diagonal grip.
Right-click its header to reset its position and size.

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
A joint keeps changes to its anchor and orientation in the draft until you apply them.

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
The **Restart** arrow resets the world and simulation hosts from the retained capture without compiling code.
**Stop** followed by **Play** checks current inputs and reuses a matching application build.
Starting a fresh simulation host can take a few seconds even when no code is compiled.
**Restart from current source** checks the current files and preserves the previous capture if preparation fails.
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
For interface changes, follow the [Studio review criteria](AGENTS.md#review-every-part-of-the-experience) and use Computer Use to exercise the affected workflow in the native app.
For CLI changes, exercise the commands directly, including failure and recovery.
Identify [temporary test builds](AGENTS.md#distinguish-testing-from-completion) and describe their limitations when handing them over.

For a batch of interface changes, `cargo test --locked --workspace --no-run --timings` builds the test targets and the desktop executable used by the CLI tests.
With Cargo's default target directory, you can use `target/debug/phoxal-studio` in a disposable native review bundle.
Run the workspace tests and any applicable exact CAD checks against the build under review.
Build the native CAD worker when its source changes and keep its matching Frameworks directory beside it.
Close the review instance after verifying the workflow.
Record simulation, native interface, and physical evidence against the environment where each ran.

## License

[GNU Affero General Public License, version 3](LICENSE).
The bundled SDK, Library, and third-party assets carry their respective licenses.
