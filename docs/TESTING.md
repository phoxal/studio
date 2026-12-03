# Studio platform and testing policy

## Platform scope

Polish and qualify Studio v1 on macOS first.
Linux is the next desktop target after macOS v1, with Windows a likely later target.
Linux and Windows implementation and release qualification are outside the current milestone.
Keep shared code portable now so those ports can reuse the same application behavior and tests.
Prefer portable dependencies and standard Rust facilities.
Keep native windowing, file dialogs, menus, shortcuts, packaging, and desktop automation details at explicit platform boundaries.
Record which platform each test actually ran on.

## Qualification approach

The approved v1 approach distinguishes testing Phoxal itself from qualifying a robot with it.
| Level | Evidence |
| --- | --- |
| Unit | Isolated calculations, validation and state transitions with controlled inputs and time |
| Integration | Observable behavior across subsystem boundaries in focused representative fixtures |
| Simulation | The System meets its authored objectives in a specified modeled world |
| Physical | The actual target and hardware meet measured expectations under authorized conditions |
| Acceptance | An engineer or external agent can complete the requested engineering workflow using Phoxal |

Record implementation evidence, native desktop evidence and physical evidence against their actual source and environment.
During the redesign, use the focused checks needed for a working commit and reserve broader runs for the relevant qualification checkpoint.
Use the [implementation plan](IMPLEMENTATION.md#8-qualify-v1-through-engineering-workflows) for the distinct engineering readiness and physical robot gates.

## Test interfaces

| Layer | Product interface under test | Location |
| --- | --- | --- |
| Unit | Private logic, layout, and invariants | A test module in the same Rust file as the implementation |
| CLI integration | The actual binary, command arguments, exit status, output, and files | The owning Cargo package's integration tests |
| Offscreen UI | Workbench rendering through egui, synthetic widget input, actual workflows, and reports | The application package's private UI qualification tests |
| Manual desktop review | The normal Studio executable or bundle, its displayed window, and native interactions | Computer Use on the host Mac |

Build and launch the normal product for black-box tests.
Use regular module declarations and crate dependencies in production and keep application internals private.
Do not import application source into integration tests, widen visibility for tests, or add production-only-for-testing switches.
See the [Rust guidelines](../RUST_GUIDELINES.md#testing-and-review) for test placement.

Use explicit time, known geometry and direct state advancement for unit tests.
Keep simple logic checks independent of network, graphics, managed VMs and physical Hosts.
Assert current observable contracts so architecture changes can retire obsolete implementation-level checks.
Provide a small SDK harness for testing reusable Behaviors with ordinary Cargo tests, typed inputs and outputs, and controlled time.
Qualify the same Behavior code in representative Systems with different hardware or geometry.

Keep integration fixtures focused on complete boundaries such as Button and LED, a composite arm, differential drive, camera and perception, modeled Battery telemetry, Linux Host capture and execution, or Studio and CLI transactions.
Exercise failure paths for missing dependencies, invalid geometry references, incompatible payloads, command expiry, unavailable sensors, lost Hosts and edit conflicts.
Check each fixture for a concrete outcome and useful diagnostics.

## Manual review and defect handling

Follow the [feature completion rule](../AGENTS.md#feature-completion).
Before completing a Studio feature or bug fix, use Computer Use to launch the actual app on the host Mac and exercise the affected workflows.
This manual review can take place while the user works in other apps.
Use disposable fixtures and check behavior, layout, modal dimensions, labels, and feedback in relevant states.
For every screenshot reviewed, record the workflow state, what the engineer can see or infer, and any specific change needed in the feature's qualification notes.
Review hierarchy, alignment, spacing, contrast, action labels, and the next step after an empty state, warning or failure.
Fix the issues observed in the workflow, repeat the interaction, and inspect a fresh screenshot before closing the feature.
If the screen meets the design, record the concrete observation that supports that judgment.
Close the Studio instance used for testing when the review ends.
Start the native visual review at the default interface scale (100%) in a typical window.
Check the desktop layout at 1440 × 900, 1280 × 800 and the compact minimum of 1024 × 640 logical points at the same scale.
Defer testing text, dialogs, focus, and action reachability at other interface scales until Studio offers interface zoom again.
Reproduce defects encountered during review, including defects outside the workflow under test.
Fix clear, safely scoped defects and repeat the affected workflow.
If a defect needs a design decision or a broader change, share its reproduction steps, expected and actual behavior, and any useful evidence with the user.
Record the manual workflows exercised, defects fixed, and open findings in the handoff.
Add or update focused automated tests for the changed behavior and fixes at the closest supported boundary.
For native OS controls, automate the corresponding Studio action and outcome where possible and record what the manual review covers.

Use focused Cargo tests during development.
For qualification, select applicable broad checks from the repository root.

```sh
cargo fmt --package phoxal-studio -- --check
cargo test --locked
cargo test --locked --test cli
cargo test --locked --test boundaries -- --ignored
cargo test --locked --workspace -- --test-threads=1
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --package phoxal-tooling --package phoxal-project --package phoxal-geometry --package phoxal-runtime
```

Run `cargo test --locked --workspace` from the [standalone SDK repository](https://github.com/phoxal/phoxal) to check `phoxal` and its macros.
The Studio suites require a working native Rust toolchain and the Cargo dependencies used by the fixtures.
Fixtures that compile or execute authored simulation code use the same managed builder and runtime as the product.
This includes powered motor, battery, sensor, multi-Host and captured Inspector fixtures.
Standalone System Build qualification uses the authored Host and the managed builder for retained artifacts, cancellation and source diagnostics.
The Driver configuration and independent Host fixtures exercise the managed Free Play path.
Run recovery uses that path for compiler diagnostics, failed replacement of a paused capture, source navigation and Retry.
The Scenario model and typed Controller qualification use the managed builder and runtime for retained executables, test outcomes, separate free simulation, parameter sweeps, compiler recovery, typed commands, physical interventions, motor work and Driver diagnostics.
Offscreen Scenario runs also use managed Linux.
Offscreen layout, source editing and passive viewport checks run without a prepared guest.
Powered catalog examples and the Free Play worker's camera reset and interruption checks use managed Linux.
Catalog checks that only exercise authored geometry, built-in sensors and passive physics run without a prepared guest.
Missing-manifest checks cover the actual CLI and Scenario runner without requiring a prepared guest.
The CLI execution fixtures use the managed path.
Run the cases marked as requiring a provisioned environment on Apple silicon after preparing the builder and runtime.
Keep ordinary framework unit tests independent of guest setup.
Use harmless fixtures to check workstation file and credential isolation, offline execution, and the absence of a local fallback when preparation fails.
Use the managed Linux, CAD worker and physical qualification fixtures with their respective setup and platform requirements.
The CLI integration suite invokes subcommands on the same `phoxal-studio` executable against disposable Scenario copies.
Use the [test fixtures](../tests/fixtures/) for targeted checks.

## Library and Examples test inputs

Tests that exercise real Library definitions or runnable Examples open those files at runtime.
From a standalone Studio checkout, set `PHOXAL_TEST_DATA_DIR` to an absolute directory containing `library/` and `examples/` prepared from the exact source revisions under test.
Keep both directories under that one root so existing relative references resolve in copied fixtures.
Use the snapshot contents at each repository root inside its respective directory.
For tests that exercise the application's installed Library, use `PHOXAL_LIBRARY_CACHE` and install the same Library tag and commit with `phoxal-studio library fetch`.
Studio's Cargo boundary check inspects the Studio workspace, the authored fixture packages, and the external Library and Examples snapshots.
It also resolves the pinned SDK to check its dependency boundaries.

CI compiles the managed Linux launcher on Apple silicon macOS, fetches the exact public Library and Examples revisions, and installs the pinned Library before running the workspace tests.
The workspace suite covers the native Host, runtime and CLI.
CI fetches the exact SDK checkout's locked host dependencies before running the offline Cargo boundary audit.
Clippy warnings fail the workflow.
Run native manual review and managed Linux Scenario tests on suitable hardware.

### Public Library and Examples qualification on December 3

On Apple silicon, Studio at `6f9e2fa` ran the locked workspace suite against Library `v0.1.0` at `dc0f17f4ce0c8931cc29aa67d5244161389ddfd1` and Examples at `2dde4a04abcd8d9a872d6ffb2121ee98ea92e685`.
The suite passed 1,044 tests with zero failures and 192 ignored tests.
The separate Cargo boundary audit passed against the same revisions.
The native CAD worker also passed the two focused Pattern and downstream Fillet checks and the three CLI regressions for CAD history and repetition.

### Standalone macOS qualification on December 3

All workspace test targets compiled in a Studio-only checkout.
The Library input was the exact `741c491df9feb9c0f8b9f60ce78bc9318c3ec76e` candidate, and the Examples input was the tree from `97d05bed`.
The CLI suite passed 36 runnable tests and reported 59 tests that require additional setup or managed environments.
The offscreen Studio run passed 772 tests, reported 129 ignored tests, and completed with 15 assertion failures.
All 15 failures also reproduced from the unchanged `97d05bed` checkout.
Open checks cover Resources and sampling feedback, Attachment offset details, recovery framing, annotation and Inspector placement, Structure resizing and restoration, occurrence labels and search, and the compact Test target menu.
The current Design refinements govern the visual review of those workflows before updating their assertions.

After the occurrence Inspector follow-up, the offscreen suite passed 778 tests with 129 ignored and 10 failures.
The Browser, annotation boundaries and Connection rows passed against the anchored Design layout, and the compact connected Component retained its read-only status.
The remaining failures cover Resources, sampling feedback, Attachment details, recovery framing, object drafts, occurrence editing and search, and the compact Test target menu.

After the Test target and draft status follow-up, the offscreen suite passed 783 tests with 129 ignored and six failures.
Resource assignment, sampling feedback, the compact target menu, CAD parameter quit protection and short native confirmation geometry passed.
Remaining failures cover Attachment details, recovery framing, object draft selection, occurrence editing and search.

After the Attachment and Design draft follow-up, the offscreen suite passed all 790 runnable tests with 129 ignored and zero failures.
Native review covered the Attachment at both desktop sizes and the minimum size, reused occurrence search and drafts, Solid draft ownership, and recovery framing with a retained field draft.

The Library Cargo follow-up passed 791 runnable offscreen tests with 129 ignored and zero failures.
The standalone Examples validation covered all 30 Project manifests against the exact Library snapshot.
The native Controlled Rover Scenario passed all three assertions using the Project pin for both its model and Rust sources. [Full-window Results review](DESIGN_REVIEW_EVIDENCE.md#controlled-rover-from-standalone-examples)

The Studio-only checkout passed 1,035 runnable workspace tests against the standalone Library and Examples trees, with 191 tests requiring separate setup.
The Cargo boundary audit passed against the same inputs.
The Apple silicon candidate bundled 85 entries from Library `v0.1.0` and displayed them in Studio from an empty user Library cache.
A source build with an empty cache reports how to install the Library.

## Robot Scenarios and physical evidence

Use a Scenario with an identified Scene and initial conditions, logical duration, owned interventions, assertions and seeds.
Assert the modeled world's physical result independently of the robot program's own reports.
For example, assert that a collected object is inside the container after the pickup.
Report Passed, Failed, Error, Timeout and Cancelled outcomes separately from whether the result is Current or Outdated.
Keep the current result and allow explicit JSON export.
Run multiple seeds sequentially where variation matters and make failing seeds available for individual reruns.
Record the source, target and execution conditions, and compare repeated runs within measured numerical tolerances.

Associate Component qualification with the exact published definition version and record the tested setup, conditions and measurements.
Useful experiments include actuator response, encoder timing, camera latency and depth validity, Battery discharge, and Vacuum engagement and release.
Keep small reproducible reference datasets or fixtures alongside the definition where useful.
Use explicitly authorized hardware sessions to verify the physical target and safety behavior.

## CLI-assisted engineering acceptance

Give Codex a clean Project and discoverable CLI help.
Have it reuse Components and Behaviors, create an editable mechanical part, connect and configure the System, and diagnose and rerun Scenarios using structured and visual feedback.
Verify the authored Project remains understandable, editable and reversible in Studio, with an exportable bill of materials and printable geometry.
Record human intervention, unsuccessful commands, duplicate functionality and progress against the original acceptance criteria.

## Performance checks

Run focused performance probes when a change affects execution throughput, contacts, rendering, or playback cadence.
Compare the same hardware, build profile, fixture, and playback mode.
Record simulation throughput, step cost, or frame cadence according to the behavior being investigated.
Keep simulation-time measurements distinct from renderer timings.
Establish representative workloads for CAD regeneration, rendering and idle use, physics and callbacks, sensor transfer, compilation and VM startup, CLI transactions, and physical target execution.
Set regression thresholds from measured workloads.

```sh
cargo test --locked ur5e_performance_assessment -- --ignored --nocapture
cargo test --locked benchmark_asphalt_contact_clustering -- --ignored --nocapture
```

Run these wall-clock probes without concurrent builds.
Use the results as observations for the measured workload.

## Qualification checks

Stage qualification by cost and environment.
Use formatting, linting, compilation and deterministic tests for routine checks.
Run representative boundary fixtures and headless Scenarios when qualifying changes that affect those paths.
Qualify ARM32 and ARM64 profiles when build environments change and run numerical experiments for physics changes.
Use release checkpoints for complete reference workflows and representative performance checks.
Run physical qualification in controlled, explicitly authorized hardware sessions.

## Offscreen Scenario checks

Run `sh studio/scripts/test-offscreen.sh` on Apple silicon to check Scenario execution and result history without opening Studio.
Pass `pass`, `fail`, or `current_result` to filter by outcome.
The command builds one Cargo test executable and uses disposable application state, fixtures, reports, and build caches by default.
Set `PHOXAL_STATE_DIR` to an isolated profile with the managed Linux environment already prepared and optionally set `PHOXAL_BUILD_CACHE` to reuse compiled applications.
Without a prepared environment, the first run prepares it automatically.
The tests feed egui events into the workbench, run the Scenario program, check the result drawer, and verify the JSON report written by the export code.
These tests run without a desktop session.
Use Computer Use to confirm the native Save panel, folder choice, and written artifact on macOS when reviewing changes to the export flow.

## Deferred desktop E2E automation

Defer desktop E2E automation while Studio is under active development and the team is deciding on an approach.
When work resumes, the tests should consume an already-built Studio executable or app bundle, drive its visible UI with operating-system keyboard and mouse events, and verify visible results or written artifacts.
Choose the framework and local and CI setup at that time.
