# Phoxal Studio

The viewport preview opens a simulated room where you can drive a rover, see through its camera, move objects and build a second robot.
You can operate the devices directly without writing code, compiling a program or connecting hardware.
Teaching a neural network and checking what it has learned are future work.
The instructions here describe this checkout and may differ from the [published Apple silicon macOS builds](https://studio.phoxal.com/download/).

## Drive the rover

1. Press and hold **Hold to drive** at the bottom left of the viewport.
   The simulation starts and both wheels turn.
   Release to coast or hold a direction to turn or reverse.
   On a fresh launch, the forward button has keyboard focus, so you can also hold Space to drive.
   Compare the two encoder readings with the view from the front camera.
2. Choose **Edit start** and drag the orange crate to the other side of the rover’s path.
   A drag moves it at its current height and counts as one undoable edit.
   Drag **Lift** or **Turn** beside the crate to change its height or angle.
   For a precise move, choose **Exact placement**, enter `-390` mm for Y and choose **Apply**.
3. Choose **Play changes** and look at the new camera image before driving.
   Click the image to inspect the simulated D435’s color and depth samples.
   Move the pointer across the picture to read individual pixels.
   **Reset run** always returns to the start captured by that run.
   Press Escape to release a command.
   Pausing, changing robots and switching tabs also release held commands.
   Press again after resuming.
4. Press **Command-S** on macOS and choose a name and a folder.
   The first save ends the current run.
   Keep the whole folder, including its project file, robot and parts.
   Opening the room again restores the starting arrangement at rest.
   To keep the current simulated positions instead, choose **Use current poses as start** in **Run options** before saving.

Each fresh starter has its own editable copies.
Driving alone creates no entry in Recent and needs no save decision.
Use **Open** and choose **Open starter room** for another fresh copy.
An explicit file, an interrupted draft or an enabled preference to reopen the last document can take precedence at startup.

## Build in an empty room

1. Choose **Start empty** and drag **Place a box** onto the floor.
   You can also click the tile to preview the box and adjust **Height above floor**.
   Choose **On floor** to remove the gap or leave a gap and press **Play** after placement to watch it fall.
   Choose **Stop** to return to the starting arrangement.
2. Right-click a clear patch of floor and choose **Build robot here**.
   Place the chassis, then drag a **DDSM115** from **Fit a device** onto a side face.
   You can also click the motor to preview a free side.
   Check the fit and choose **Place Component**.
   Repeat on the opposite side and add a **D435** on top.
   Drag a fitted device along its face or use **Offset** and **Turn** to adjust it.
   In a saved room, placing a new device records its Library version, even if you later undo the placement.
   Save the room to keep the arrangement.
3. Choose **Return to room**, then **Play**.
   If several robots are present, choose which one to control.
   Try each motor and look at the encoder readings before running the pair together.
   A positive speed is relative to that motor’s axis.
   For the mirrored fittings above, try `2` rad/s on the left and `-2` rad/s on the right.
   Select both motors, then press and hold **Hold to run together**.
   Release to coast.
   Only the supplied rover has preset steering directions.

## Open a document

Choose **Open** for files, recent work, the starter and settings.
For more examples, clone [Phoxal Examples](https://github.com/phoxal/examples) and choose **Open Document…**.
Open `robotics/controlled-rover/system.xml` to explore a System or `getting-started/scenario-basics/scenario.xml` to run a repeatable test.
Choose **All recent files…** from **Open** to find a saved room by name, location or tag.
Use the arrow keys to highlight an available file and Return to open it.
If you moved the folder, choose **Locate…** to reconnect its entry.
Each document has its own tab.
Opening it again returns to the existing tab.
Use the close button inside the tab to close the document.
The Back and Forward arrows retrace document and activity changes.
Closing a document removes its visits from history.
In **Project**, click a definition to inspect its location, then use **+ Tab** or double-click to open it.
If the definition is already open, **→ Tab** returns to its current view.
While editing a robot in a room, double-click the room in **Project** or choose **Return to room** to get back to the same arrangement and camera angle.
A filename distinguishes documents of the same type with identical names.
Click a collection name to inspect its contents and use its chevron to expand or collapse the list.
The **+** in **Project** creates a reusable definition.
The **+** in the **Browser** works on the current document.
Robots and parts have a left activity rail for design, wiring and hardware testing.
Hover over an icon to see its activity name.
The docked browser lists the current activity’s contents, and the tools sit above the viewport.
Drag the browser divider to resize it, or collapse the browser for more drawing space.
Use the disk icon or press **Command-S** on macOS to save the current document.
The amber dot marks applied changes that still need to be saved.
On macOS, the native **File** menu also offers document commands.
Click a unit in the status bar to open the settings that control it.
Choose **Settings…** from **Open** or press **Command-,** on macOS to change Studio preferences across documents.
Use the sidebar for appearance, navigation, snapping, external tools, build output, simulation overlays, diagnostics, and new work locations.
**Apply** saves changes and keeps Settings open, **OK** saves and closes, and **Cancel** discards changes made since the last Apply.
**Restore Defaults** can reset the selected page or the full Settings draft.

### Rooms, links and starting poses

A room uses an ordinary Scenario in a local Project.
New rooms use default ground until you choose a Scene.
A Scenario keeps its own participant placements and overrides for its linked Scene.
You can also open and play a Scene directly.
The floor grid helps judge distances without changing physical contact or sensor data.
Drag empty space to orbit or choose **Pan on empty drag** to move the view sideways.
Use **Snap movement** to snap moves and turns, and right-click it to set the increments.

To add a whole robot or a part, choose **Add to room** and **From Library…**.
Search by name, then choose **Preview placement** or press Return for a single match.
Studio suggests a position beside the existing objects.
Move it or enter a position, then choose **Place System** or **Place Component**.
Cancel leaves the room and the project file unchanged.
Confirming a new Library choice records its version in the project file.
Save the room to keep the placement.

Choose **Place in a room** from a Component or System.
A saved design stays linked to its file.
The room keeps its own project file for any parts or robots you add.
Studio anchors a standalone fixed triangle mesh such as the Library ramp during play.
You can still move it in the starting arrangement.
If a linked mesh goes missing, restore the named file and press **Play changes** to retry from your edits.
**Back to run** returns to the previous capture while the file is unavailable.
A new or edited design contributes an independent copy including applied edits.
A linked file uses the version saved on disk, even when a separate tab has unsaved changes.
On first save, choose **Review edits** to visit a changed source, then save the edits there if you want to share them.
**Save without linked edits** keeps the link and leaves those changes in the other tab.
The link will follow future saves to the source file.
Keep linked files available when moving a room to another computer.
The initial save location defaults to `~/phoxal/rooms`.

### Measurements and controls

Select an object during playback to see its simulated state.
In manual playback, select a wheel to try its motor independently.
Drag a loose object to pull it through the simulation without editing its starting pose.
Choose **Edit start** to move the corresponding object in the starting arrangement.
In manual playback, open **Run options** and choose **Camera views and plots** to arrange additional feeds and measurements.
Select **Close extra views** to return to the outside view and the onboard camera.
During programmed simulation and hardware testing, use the browser to inspect public Controller inputs, state and events.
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
Select an input or its **History** button to see commands accepted for delivery.
Check the feedback to see what the robot did.
Continuous commands renew only while held.
Release the original key or mouse button to stop sending.
Pause or loss of focus ends the hold and requires a fresh press.
**Last input** shows when a program input was last accepted for delivery.
A command that the program already received can still have an effect until its lifetime ends, and the robot can coast.
Simulation timestamps use simulation time and hardware command receipts use local elapsed supervision time.

Choose **Views** to add or hide panels.
Drag a panel title onto another panel to swap them, or drop it near an edge to split that space.
Drag the divider to resize the views.
Double-click a title to maximize or restore a view.
Open charts, camera feeds or Robot data in separate windows and close them to dock them again.
Studio remembers the layout separately for each document and target.
Use **Layout** to balance panels or restore the defaults.
During programmed simulation, choose **Controller** or an input in the browser to open the command panel.
It starts hidden so you can see the robot and its readings.
When there is room above the readings, the panel opens there.
Right-click its header to reset a position or size you changed.

In the simulation, **3D view** is optional.
You can keep it small beside multiple plots or hide it.
Choose a signal from **Views** to keep a chart in your saved layout.
In **Simulation only**, choose **Show Charts** to inspect the selected object below the live views.
Use **Add to Plot…** to pin a signal there while you inspect other objects in this capture.
Collapse the bottom panel to make room for the robot again.
Drag within a chart to pan, use the arrows to step through samples, and use **+** and **−** to change the time span.
**Follow** tracks the current time and **All** fits the available history.

Open **Timeline** and scrub to inspect recent simulation frames without changing the running world.
Use **Events** to jump to recorded actions and messages.
Replay catches up at twice the running speed or plays a paused recording at normal speed.
Choose **Back to live** to use robot inputs, grabs and simulation overrides again.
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
To operate the devices directly again, stop playback, choose **Manual** in **Run options** and press **Play**.

### Hardware

Choose **Hardware Test** on the activity rail to test a saved System on an authorized Development Host.
Hardware inspection shows Controller feedback.
The current Host interface supplies neither a live 3D pose nor a camera stream.
Use **Test setup** to review the connection and **Inspect robot** to return to the Controller.
A Component can choose a bench System that references it and supplies the Host and device configuration.

## Check individual devices

Open `robotics/differential-drive/system.xml` in Phoxal Examples.
Select **Left wheel** to inspect the model, output limits, encoder units and timing.
Check the approximation notes before using a result to predict hardware behavior.

1. Choose **Place in a room**, then **Play**.
   In manual simulation Studio leaves the robot programs off and sends no commands to physical hardware.
2. Select both wheels and set their signed speeds.
   Try +2 rad/s on the left and -2 rad/s on the right for the mirrored axles in this example.
3. Choose **Check motion** to test a 0.4 second command in a separate copy of the starting scene.
   Compare simulated axis speed with encoder feedback.
   The check measures primary body travel and watches for rest for up to two seconds after release.
   A warning means the measured travel is only the distance observed so far.
   Changing the commands or simulation settings clears the previous result.
   With the motors unselected, use **Check alignment** to verify sensor direction and freshness.
   Choose **Camera views and plots** in **Run options** to arrange additional feeds.
   Live encoder readings appear by each motor, separate from the recorded check results.
   Try the RealSense D435 on its own to see a temporary target, compare color and depth images, and check how many pixels returned depths.
4. Use **Hold to run** for an individual device or **Hold to run together** for the selected group.
   Select a joint to inspect its actuator limits, encoder readings and the settings used for this run.
   For a single motor, fold **Device controls** away to use the hold control in the inspector.
   Releasing, pressing Escape or losing focus ends the command.
   Wheels may coast.
   Use **Stop** to end simulation and select the original tab to return to the assembly.
   Replay is read-only.

The short checks are for simulated devices.
They do not change the robot, train a policy or certify a physical device.

## Inspect existing software

With playback stopped, choose **Installed programs** in **Run options**, then **Play**.
This runs the existing Drivers, Controllers and Behaviors.
The first managed run may prepare an isolated Linux environment.
Progress and failures appear in the startup view and Build Output.
Later runs reuse the prepared environment.
Differential drive and computed odometry provide temporary comparisons for motion and feedback.
Use **Wiring** and **Diagnostics** on a System to inspect programs, settings, connections and compatible inputs, or to validate the System.
Choose **Run Test…** in a saved room with a Rust test.
Run in the viewport to watch, or run in the background and keep working.
Choose **Run options → Run Folder Tests…** to run all tests in the same folder and its subfolders.
Starting a test saves the changes applied to that room.
Results identify the seed, checks and whether the source has changed since the run.
A folder report counts cases across all selected tests and seeds.
Select a case to review its individual checks.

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
Clear **Attach to** before placing to leave a part independent for a different connection.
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

Drop one GLB into a room or choose **Import GLB…**.
Choose **Chassis** to fit devices to the model or **Object** to place a prop.
Review the dimensions, floor clearance and collision shape in the preview.
Studio estimates mass from the simulation material.
Drag the mass field or enter grams to scale the inertia for a uniform mass distribution.
If Studio cannot verify a closed volume, **Use convex hull** fills gaps and recesses for contact.
Accept that approximation only if it suits the task, or cancel and revise the mesh.
Confirm the placement and save the room to keep its copy of the mesh.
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

Use `phoxal-studio run component.xml --steps 40` or `phoxal-studio run system.xml --steps 40` to try a saved definition on default ground.
The detached `run` command uses saved input and runs installed programs by default.
Use `phoxal-studio run scenario.xml --manual --steps 350` for direct simulation without executing project programs.
The desktop starts in manual mode.
Program builds, programmed runs and tests resolve the environment from the authored Host.

To interact with an open room, use `phoxal-studio studio list` and select the matching entry and session ID.
Use `phoxal-studio studio run inspect --session "$session"` to read its current `state_revision`.
For a stopped room, start manual playback with the following command using that revision.

~~~sh
phoxal-studio studio run start --session "$session" --if-state "$revision" --manual
~~~

Wait for inspection to report a running manual simulation.
`manual_participants` lists the occurrence IDs and names of the robots and devices you can control or inspect.
When there is more than one, select an ID explicitly in Studio or use the following command with a fresh revision.

~~~sh
phoxal-studio studio run select --session "$session" --if-state "$revision" --participant rover
~~~

Selection changes the active robot in the app.
An attached client cannot change it during a hold.
Check `selected_participant` and use the current device addresses for that instance.
For the original starter rover, save the following as `drive.json`.

~~~json
[
  { "target": "rover/left/axle", "command": { "velocity": 1.4 } },
  { "target": "rover/right/axle", "command": { "velocity": -1.4 } }
]
~~~

Read the latest revision into `revision` before issuing the command.

~~~sh
phoxal-studio studio run hold --session "$session" --if-state "$revision" --duration-ms 1200 --input drive.json
~~~

A hold requests all listed outputs together for 50 to 10000 milliseconds of wall time.
Use **Release control** in the app or press Escape to end a hold early.
Disconnection, pause, replay, reset or a change of robot also ends the request.
The receipt identifies requested commands and simulation times.
A competing control or a stale revision is rejected.
Review the current state before trying again.

To see what happened during a hold, read the motor targets, measured encoder speeds and chassis pose at the same tick from another terminal.

~~~sh
phoxal-studio studio run observe --session "$session" \
  --target rover/left/axle --target rover/right/axle --target rover/frame/chassis
~~~

One address returns one object in `observation`.
Repeating `--target` returns an array in the order requested, with up to 32 distinct addresses.
Check the sample time and validity on each sensor reading.
The robot’s sensors can update at different rates even when read together.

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
**Reset run** restores the starting positions and any simulation hosts from the retained capture without compiling code.
**Stop** followed by **Play** checks current inputs and reuses a matching application build.
Starting a fresh simulation host can take a few seconds even when no code is compiled.
**Play changes** checks the edited setup and preserves the previous capture if preparation fails.
Scenario results show assertions, bounded diagnostics, and candidate identity and can be exported as JSON.

## Build from source

Use Rust 1.99.0 in the repository root.
A source build needs the rover’s pinned Library before the first launch.
The packaged app already includes it.

~~~sh
cargo fetch --locked
. .github/library-release.env
cargo run --release --locked -- library fetch --tag "$LIBRARY_TAG" --commit "$LIBRARY_COMMIT"
cargo run --release --locked --offline
~~~

If you already have the Library repository beside Studio, append `--repository ../library` to the Library fetch command to use that local copy.
If Studio is already open, choose **Open** and then **Open starter room** after fetching the parts.
You can also use **Start empty** to try a falling box while the Library is unavailable.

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
The bundle check runs the [starter room](studio/assets/starter/scenario.xml) with empty caches and verifies a fresh camera frame with both motors idle.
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
