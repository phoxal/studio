# Phoxal Studio

We are redesigning Studio around teaching robots in simulation and checking how well they work independently.
The Phase 1 preview lets you assemble a robot, try individual devices together in simulation, and run repeatable tests.
It does not yet teach or train a neural network.
The instructions here describe this checkout and may differ from the latest published alpha.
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
Use the sidebar for appearance, navigation, snapping, external tools, build output, simulation overlays, diagnostics, and new work locations.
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
Choose a signal from **Views** to keep a chart in your saved layout.
In **Simulation only**, choose **Show Charts** to inspect the selected object below the live views.
Use **Add to Plot…** to pin a signal there while you inspect other objects in this capture.
Collapse the bottom panel to make room for the robot again.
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
Expand **Simulation settings** to adjust the selected device.
Changes apply immediately and survive a playback reset.
The heading shows **Changed** until those settings return to their defaults.
**Reset to defaults** restores the selected model's authored values.
When a program controls the outputs, return to **Devices → Capabilities → Try manually** to operate the components with programs off.
Choose **HW Test** on the activity rail to test a saved System on an authorized Development Host.
Hardware inspection shows Controller feedback.
The current Host interface supplies neither a live 3D pose nor a camera stream.
Use **Test setup** to review the connection and **Inspect robot** to return to the Controller.
A Component can choose a bench System that references it and supplies the Host and device configuration.

The first managed run may prepare an isolated Linux environment.
Progress and failures appear in the startup view and Build Output.
Later runs reuse the prepared environment.

## Try a robot without writing code

Open `robotics/differential-drive/system.xml` in Phoxal Examples.
Choose **Devices** and select **Left wheel**.
**Capabilities** shows the motor limits, response model, encoder units and timing.
Check the approximation notes before using a result to predict hardware behavior.
For your own assembly, use **Add from Library…** to place a model.
When a device needs a resource, review the issue on the Capabilities page and choose a compatible provider.
Use **Hardware** on a System for physical interfaces, wiring and Host configuration, or **Setup** on a Component for its capabilities.

1. Choose **Try manually** to put a temporary copy of the assembly on the ground.
   Applied edits are included even before saving.
   The simulation leaves robot programs off and sends no commands to physical hardware.
2. Select both wheels and set their signed speeds.
   Try +2 rad/s on the left and -2 rad/s on the right for the mirrored axles in this example.
3. Choose **Check motion** to test a 0.4 second command in a separate copy of the starting scene.
   Compare simulated axis speed with encoder feedback.
   The check measures primary body travel and watches for rest for up to two seconds after release.
   A warning means the measured travel is only the distance observed so far.
   With the motors unselected, use **Check alignment** to verify sensor direction and freshness.
   Use **Views** to choose which camera feeds appear alongside the 3D view.
   Live encoder readings appear by each motor, separate from the recorded check results.
   Try the RealSense D435 on its own to see a temporary target, compare color and depth images, and check how many pixels returned depths.
4. Hold **Hold to run** for continuous control in the live simulation.
   Releasing, pressing Escape or losing focus ends the command.
   Wheels may coast.
   Use **Stop** to end simulation and **Back to devices** to return to the original assembly.
   Replay is read-only.

The short checks are for simulated devices.
They do not change the robot, train a policy or certify a physical device.

## Inspect existing software

Existing examples can still run their Drivers, Controllers and Behaviors through **Simulate**.
Differential Drive and its odometry provide temporary reference results for motion and feedback.
In **Devices → Diagnostics**, inspect existing programs, settings, connections and compatible inputs, or validate the System.
**Try manually** and a programmed run have separate control paths so they cannot issue competing commands.
Use a saved Scenario and choose **Run Test…** in Setup for repeatable assertions.

### Working with Rust outside Studio

**Open Code** hands a Driver, Controller, Behavior or Scenario package to your configured editor.
Choose an editor at first use or change it in Settings.
If it is unavailable you can choose a replacement or cancel without changing the source.
Keep Rust files and Cargo dependencies in that editor and save there before retrying a simulation.
Studio checks the saved inputs again during preparation and keeps changes out of a running simulation until you rebuild.

Select an editable compiler location in Build Output to open the original source.
RustRover, Visual Studio Code and Zed accept a line and column.
For another command-line editor, Studio passes the file as one argument and supplies the one-based position in `PHOXAL_SOURCE_LINE` and `PHOXAL_SOURCE_COLUMN`.
Generated files, dependencies and read-only sources remain diagnostic information.
Managed builds still run in the isolated Linux guest.

If an earlier session left Rust drafts, the recovery dialog lets you copy their text.
Choose **Recover**, then **Save** before editing those files externally.
A conflicting disk change blocks a write and keeps the draft available.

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

### Prototype a part

Start in **Design** on a Component with its own Solids.
Use **Solid** to place a box, cylinder, sphere or capsule.
Drag a handle or type a dimension, then confirm the placement.
Use **Move** to position or rotate it and **Snapping** in Settings to adjust the increments.
Shift-select several parts to move them together.
To keep selected Solids together in simulation, choose **Group with fixed joints** from the **+** beside Joints.
This keeps each shape separate and preserves moving joints inside connected mechanisms.

- For a chassis, make a box 240 × 160 × 25 mm.
  **Round edges** rounds every edge of a box.
  Keep the radius below half the smallest dimension.
- For a ramp, choose **Extrude** and the **Ramp** profile.
  Set the run, rise and total depth, then choose **Create solid**.
  Symmetric extrusion places half the depth on each side of the profile.
  You can also extrude a rectangle, circle or polygon in either direction.
- For a wheel rim, choose **Revolve**, select a rectangle, and move it away from the axis with **Offset from axis**.
  A full turn produces a ring.
- For a hollow container, place a 100 × 80 × 80 mm box inside a 120 × 100 × 80 mm box and raise the inner box 10 mm.
  Choose **Combine**, keep the larger box as the target, and **Cut** with the smaller one.
  Check the opening in the preview and choose **Apply cut**.
  Use a cylinder as the cutter for a round hole.

**Combine** can also merge two intersecting Solids or keep just their intersection.
Applying consumes the second Solid and keeps the target’s name, position and material.
A primary body or a part still in use cannot be consumed.
If only one of the selected solids can be removed, Studio puts the other one under **Keep**.
A failed preview leaves both originals intact.
Correct the inputs or press Escape to cancel.
Undo restores the previous parts in one step.

### Work with meshes

Use **Import GLB…** for a chassis or other part created outside Studio.
Check the units, orientation, physical material, mass, inertia and collision geometry before simulation.
Keep detailed construction work and the original design in your external tool.
Export a GLB before bringing a STEP design into Studio.
Use Duplicate to repeat parts and **Align** to set their positions.

Extruding, revolving, rounding or combining produces a mesh with a closed collision surface.
Studio saves that mesh as a GLB beside the Component's other assets.
There is no editable feature history.
Curves use triangles, so derived mass and contact are approximate.
For Boolean operations, keep each input and the result to one closed solid with at most 16,384 triangles.
This limit does not apply to ordinary mesh import.
Check any manual mass and inertia again after a shape change.

Older definitions with named mounting points, embedded CAD features or STEP geometry need updating before use.
Studio reports the unsupported source and leaves the saved file untouched.
Work on a copy, use direct body connections and replace the old geometry with primitives or GLB meshes.

| Area | Responsibility |
| --- | --- |
| Browser | Select Solids, occurrences and relationships in their owning definition |
| Toolbar | Start authoring tools and choose viewport modes |
| Viewport | Pick geometry and physical references, edit modeling dimensions, and review the candidate |
| Inspector | Read entity properties and references and edit authored settings |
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

To create a shape from the CLI, start with a saved, closed Component and put this operation in `plate.json`.

~~~json
{
  "solid": "plate",
  "action": {
    "op": "extrude",
    "profile": { "kind": "rectangle", "width_m": 0.24, "height_m": 0.16 },
    "direction": "symmetric",
    "distance_m": 0.025
  }
}
~~~

~~~sh
phoxal-studio geometry shape component.xml --input plate.json
phoxal-studio geometry shape component.xml --input plate.json --accept "$review_token"
phoxal-studio geometry inspect component.xml --solid plate
~~~

Read the first result and set `review_token` to its `review_token` value before running the second command.
The preview leaves the document untouched.
If the inputs change, repeat the review.
Use `phoxal-studio geometry shape --help` for operations and units, or `phoxal-studio geometry import --help` to bring in a GLB.
In `geometry inspect`, `solid.physics` holds the editable settings and `solid.simulation` shows the resolved mass, local center of mass, inertia and primary contact material.
The inertia components are xx, yy, zz, xy, xz and yz in kg·m² about the center of mass.
Check `solid.collider` and any findings before using a result.
Use `geometry measure`, `geometry plane`, `geometry clearance` and `geometry attachment-fit` to check placement.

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
Choose **Open Code** for an existing Driver, or use **Open in CAD** for geometry where supported.
Author programs with the [Phoxal Rust SDK](https://github.com/phoxal/phoxal), whose exact revision is pinned in [Cargo.toml](Cargo.toml).
Studio generates source bindings in its build cache.

A Run captures validated source and steps on a logical clock.
The **Restart** arrow resets the world and simulation hosts from the retained capture without compiling code.
**Stop** followed by **Play** checks current inputs and reuses a matching application build.
Starting a fresh simulation host can take a few seconds even when no code is compiled.
**Restart from current source** checks the current files and preserves the previous capture if preparation fails.
Scenario results show assertions, bounded diagnostics, and candidate identity and can be exported as JSON.

## Build from source

Use Rust 1.99.0 and run these commands from the repository root.

~~~sh
cargo fetch --locked
cargo run --release --locked --offline
cargo run --release --locked -- library fetch
~~~

The application lives in [studio/](studio/) and builds one binary, `phoxal-studio`.
[crates/project](crates/project/) owns source sessions and recovery, [crates/geometry](crates/geometry/) mechanical geometry, [crates/tooling](crates/tooling/) source resolution and binding preparation, and [crates/runtime](crates/runtime/) managed execution and supervision.
[crates/host](crates/host/) contains Development Host tooling.

### Prototyping implementation

[Viewport handles](studio/src/construction/handles.rs) support direct placement and dimension changes.
[Shape previews](studio/src/construction/shaping.rs) prepare one draft off the UI thread.
The [desktop and CLI operation](studio/src/prototype.rs) checks the source, external inputs, physical properties and edits before applying a result.
The [geometry crate](crates/geometry/src/prototype.rs) builds profiles, combines solids using [boolmesh](https://docs.rs/boolmesh/0.2.3/boolmesh/) and checks the mesh after GLB encoding.
The same surface supplies contact geometry and derived mass properties.
[Spatial controls](studio/src/workbench/spatial.rs) share handle drawing and hit detection across part placement and assembly frame editing.

### Build the macOS package

Use Apple silicon macOS with the Xcode command-line tools, jq and the `aarch64-unknown-linux-musl` Rust target.
Set `STUDIO_TAG` to the tag matching the Studio package version.
Use the snapshot selected in [the Library release pin](.github/library-release.env).

~~~sh
. .github/library-release.env
sh scripts/bundle.sh "$LIBRARY_TAG" "$LIBRARY_COMMIT"
sh scripts/check-macos-bundle.sh target/release/Phoxal.app "$STUDIO_TAG" "$LIBRARY_TAG" "$LIBRARY_COMMIT"
~~~

The bundle includes the pinned Library and SDK, managed Linux preparation tools and the boolmesh source and license.
[The release workflow](.github/workflows/release.yml) validates the archive and prepares a draft GitHub Release.
Qualify first launch, native prototyping and a managed Scenario on the extracted candidate before publishing.
Studio and its CLI ship together through GitHub Releases.
The first-party Cargo packages have registry publication disabled.

### Verify changes

Run [the local checks](scripts/verify.sh) on Apple silicon macOS with the Xcode command-line tools, rustfmt and Clippy.
Keep local Git clones of [Library](https://github.com/phoxal/library) and [Examples](https://github.com/phoxal/examples) beside Studio as `library/` and `examples/`, or pass their parent directory to the script.

~~~sh
sh scripts/verify.sh
~~~

The script extracts pinned revisions into a temporary directory, leaving each checkout and your Studio settings untouched.
It checks formatting, the managed Linux launcher and builder, workspace tests, package boundaries, Clippy and rustdoc.
Cargo can reuse the local build cache across runs.
For a focused test that reads fixtures, set `PHOXAL_TEST_DATA_DIR` to a directory containing `library/` and `examples/`.

Keep unit tests with their implementation and drive black-box integration tests through the public binary.
For interface changes, follow the [Studio review criteria](AGENTS.md#review-every-part-of-the-experience) and use Computer Use to exercise the affected workflow in the native app.
For CLI changes, exercise the commands directly, including failure and recovery.
Identify [temporary test builds](AGENTS.md#distinguish-testing-from-completion) and describe their limitations when handing them over.

For a batch of interface changes, `cargo test --locked --workspace --no-run --timings` builds the test targets and the desktop executable used by the CLI tests.
With Cargo's default target directory, you can use `target/debug/phoxal-studio` in a disposable native review bundle.
Run the workspace tests and check the packaged CLI against the build under review.
Close the review instance after verifying the workflow.
Record simulation, native interface, and physical evidence against the environment where each ran.

## License

[GNU Affero General Public License, version 3](LICENSE).
The bundled SDK, Library, and third-party assets carry their respective licenses.
