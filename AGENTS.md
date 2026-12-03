# Studio package boundaries

All Studio packages are local and declare `publish = false`.
Follow [RUST_GUIDELINES.md](RUST_GUIDELINES.md) for implementation and verification.
Exercise user-facing changes in the native application and run the relevant automated checks before marking a feature complete.
Use [the v1 architecture](docs/PHOXAL_V1_ARCHITECTURE.md) and [implementation plan](docs/IMPLEMENTATION.md) for the approved product scope.
Use repository-local crates for cohesive subsystems with clear ownership and explicit dependencies.
Put Studio library crates in `crates/` and add them to the workspace in `Cargo.toml`.
Use [Studio architecture](docs/ARCHITECTURE.md) for current package boundaries.

`phoxal-studio` lives in `studio/` and is strictly binary-only.
Never add `studio/src/lib.rs`, a `[lib]` target, or enable Cargo library auto-discovery in this application package.
`build.rs` and the `boundaries` Cargo test enforce this rule.
Keep the native workbench and application workflows in the application source directory.
Expose one executable named `phoxal-studio` and dispatch its CLI subcommands before initializing the window.
Declare application modules privately in `main.rs`.
Use internal Cargo libraries for independently owned subsystems.
Keep unit tests in the source file they exercise and drive binary integration tests through the executable's public interfaces.
Use the [Studio platform and testing policy](docs/TESTING.md) for local and CI expectations.
Follow the [Workbench design](docs/WORKBENCH.md) and [design system](docs/DESIGN_SYSTEM.md) for user-facing changes.

`crates/tooling` is a library-only package for host-side source parsing, resolution and Driver/Scenario binding generation.
Its `src/lib.rs` is intentional and must not depend on Studio execution, GUI or the application package.
`crates/project` owns document sessions, source transactions, and save recovery.
`crates/geometry` owns mechanical lowering, GLB decoding, and collision geometry.
`crates/runtime` owns bounded native process and Linux guest supervision.
The portable `phoxal` SDK must not depend on any Studio package.
Preserve System/Scene/Scenario ownership, source transactions and the single execution path.

## Feature completion

Exercise changed user-facing workflows in the normal Studio application or CLI first.
Use Computer Use for the native application and inspect full windows at desktop and minimum supported sizes when layout changes.
Fix or report findings, repeat affected workflows, and cover the resulting behavior at the closest supported automated boundary.
Close the Studio instance after review.

## Publication policy

First-party Phoxal packages never publish to crates.io under the current publication policy.
Future Cargo publication requires explicit release authorization and the approved Phoxal registry.
Distribute the desktop application and its included CLI through GitHub Releases.

# Driver package layout

Only an integrated Component owns a Driver workspace.
Create at most one workspace in `driver/` beside its `component.xml`.
Its manifest is always `driver/Cargo.toml`.
Creation, source validation, typed edits and code opening must enforce that layout.
Do not offer an alternate Driver directory or manifest picker.
An optional Scenario test program has a separate owned Cargo manifest.
