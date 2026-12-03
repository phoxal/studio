# Phoxal Studio

Phoxal Studio brings physical Component design, System assembly, robot software, simulation and repeatable tests into one desktop application.
The included `phoxal-studio` CLI can validate Projects, build managed applications and run saved Scenarios.

## Run Studio

Open the Apple silicon macOS app and choose **Open Project or File** to work on a saved Project.
The bundled Library provides reusable Components, Systems, Scenes and Behaviors.
Use [Phoxal Examples](https://github.com/phoxal/examples) for complete Projects with pinned Library dependencies.

## Build from source

Run Cargo commands from this repository's root.
Fetch the locked dependencies before building offline.

~~~sh
cargo fetch --locked
cargo run --release --locked --offline
~~~

The Cargo workspace is rooted here.
Its default member is the binary-only application in `studio/`, and its library crates live in `crates/`.
Studio opens the workbench by default and handles `validate`, `check`, `run`, and `test` as subcommands.
For Library browsing in a source build, install the Library snapshot with `phoxal-studio library fetch`.
The [tooling library](crates/tooling/README.md) resolves source and emits bindings for the build cache.
See the [Studio documentation](docs/README.md) for architecture, source contracts, design, and testing.

## Simulation on Apple silicon

To build the app bundle, install the Xcode command-line tools, CMake, Ninja, and the `aarch64-unknown-linux-musl` Rust target.
Pass the Library release tag and its full Git commit so the bundle can include the exact offline catalog.
Supply a Git repository path or URL as the optional third argument when qualifying a local release candidate.

~~~sh
sh scripts/bundle.sh "$LIBRARY_TAG" "$LIBRARY_COMMIT"
~~~

The bundle includes that Library snapshot and the tools Studio needs to prepare an isolated Linux environment.
It also includes the CAD worker and its Open Cascade libraries.
See the [distribution guide](docs/DISTRIBUTION.md) for package verification and GitHub Releases.
Choose **Play** in a Scene or run a Scenario test to start preparation for its authored Host.
The first run downloads and verifies the required files and shows progress in the normal startup view.
Later runs reuse the prepared environment.
**Cancel preparation** stops setup before playback begins, and **Build Output** shows details if preparation fails.
Each Scenario case has its own isolated test execution environment alongside the simulated Systems.

The app bundle supports command-line execution with the same preparation.
Set `PHOXAL_EXAMPLES` to an independent Examples checkout to try this Scene.

~~~sh
target/release/Phoxal.app/Contents/MacOS/phoxal-studio run "$PHOXAL_EXAMPLES/perception/native-camera/scene.xml" --steps 17
~~~

For a saved Component or System, use `phoxal-studio run component.xml --steps 40` or `phoxal-studio run system.xml --steps 40` to preview it on default ground without authoring a Scene or Scenario.

Build, Run and Test select the environment from the authored Host.
Cargo dependency resolution, compilation and execution use managed Linux environments.
See the [Linux Host qualification guide](qualification/linux-host/README.md) for provisioning diagnostics and explicit test setup.

## Source and execution

Component, System, Behavior, Scene and Scenario definitions use `schema="1"`.
Integrated Components own physical geometry, movable Joints, capability models and optional Driver workspaces.
The Driver lives beside its Component definition at `driver/Cargo.toml`.
Use **Open Code** with the saved external Rust editor.
Use **Open in CAD** for external geometry editing where the source type supports it.
The [source guide](docs/SOURCE_AND_BINDINGS.md) describes current syntax while the domain migration removes older ownership paths.

A Scene owns its environment, initial placements and named Frames.
A Scenario captures its linked Scene independently of the interactive Run and can select a primary occurrence.
Interactive and headless simulation share fixed logical stepping and captured source.
Reset uses the retained capture and fresh runtime generations.
Restart prepares the current source and keeps the previous capture available if preparation fails.
The authored document, live simulation state and current Scenario result each have distinct controls.
Studio can inspect bounded recent logs, charts, poses and camera frames.
The current Scenario result contains its assertions, diagnostics and candidate identity and can be exported as JSON.
See the [physical model limits](docs/PHYSICAL_MODELS.md) for simulation assumptions.

### Console and property panels

The Console retains its category filters, search, duplicate collapsing, clear history and expandable structured output.
Drag its upper edge to resize it; the selected height survives closing and reopening.
Console and spatial property panels share Pop out and Dock controls with descriptive tooltips.
Property panels move by their header and keep the same draft when moved to a native window or docked again.
Closing a native utility window docks it without cancelling the draft.
Structure search and automatic selected-object reveal are shared across System, Scene and Scenario.
Removal review offers undoable dependency repairs before enabling the final removal.

### Cache maintenance

Use Phoxal > Clear Cache and Settings… on macOS to review generated artifacts and selected application configuration.
The review shows the selected size, independent category selectors and the cache location before enabling its red Clear Cache action.
Application preferences, saved panel layouts and recent-work organization have independent reset selectors that start unchecked.
Only chosen groups return to defaults, immediately and persistently; Undo settings reset restores the previous settings while the review remains open.
Authored packages, recovery drafts, and unrecognized files are preserved.
Builds and cleanup share a cancellable process and filesystem lease, including headless builds using the same cache directory.
Automatic Driver checks pause while maintenance is open; active builds must finish before clearing.
The next build regenerates removed artifacts and can take longer.
Single-choice cards retain radio semantics; menu toggles use the matching compact square mark.

## License

Studio source is distributed under the [GNU Affero General Public License, version 3](LICENSE).
The embedded SDK and Library carry their respective licenses.
