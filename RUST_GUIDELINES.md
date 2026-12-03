# Rust guidelines

These rules apply to Phoxal Rust code, developer tools, and test infrastructure.
They adapt the shared guidelines from the Phoxal organization repository and the [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html).
Apply Google's general Rust guidance when it conflicts with the imported guidance.
Apply upstream [Rust style](https://doc.rust-lang.org/style-guide/) and [Rust API guidelines](https://rust-lang.github.io/api-guidelines/) where Google gives no different rule.
Google's rules specific to Chromium, Fuchsia, or its internal build environment apply only in those environments.
Phoxal's platform, publication, and acceptance policies are project requirements.

## Code organization and style

- Write first-party product code, substantive tools, and test harnesses in Rust.
  Keep CI shell automation and test process fixtures small.
- Use Cargo crates to express real ownership and dependency boundaries.
  Keep modules focused on one concept and name leaf files after their primary item when one exists.
  Keep parent modules focused on declarations, deliberate exports, and minimal wiring.
- Keep one representation and one execution path for each concept.
  Delete obsolete implementations and compatibility code once their last supported caller is gone.
- Put behavior with the type or module that owns its invariant.
  Prefer concrete types and direct data flow.
  Introduce traits, macro generation, and shared helpers when a real use justifies their maintenance.
- Use explicit imports grouped by their defining module.
  Import types by name and qualify calls to another module's free functions.
  Limit glob imports to intentional facades, applicable third-party preludes, and narrow scopes such as inline unit tests.
- Run rustfmt and preserve formatting automation.
  Prefer straight loops when a chain obscures branching or mutation.
  Use descriptive names and give assertions context that explains an invariant or helps diagnose a failure.
- Prefer borrowing and unique ownership.
  Use deep copies and shared ownership when callers genuinely need the resulting lifetime or when the borrowing design becomes harder to maintain.
- Prefer stable Rust and ordinary language constructs.
  Limit unsafe code to necessary, reviewed boundaries and document the safety invariant locally.

## APIs and data

- Expose a surface only for a real consumer and use the narrowest visibility that meets its needs.
  Give each public item a canonical path.
  Keep implementation details out of public APIs and use ordinary visibility for handwritten and generated code.
- Use inherent methods for type-owned behavior and standard traits for their conventional meanings.
  Add trait implementations as the type's contract warrants them.
- Model meaningful choices with enums and use validated types for identity and units.
  Use named fields where positional values would obscure meaning.
  Mark extensible public enums or structs as `#[non_exhaustive]` when external callers need forward compatibility.
- Treat serialized forms, public contracts, and cross-process behavior as explicit boundaries.
  Select document versions when parsing and validate the consumed payload, units, limits, and trailing data.
  Use fixed vectors or independently acquired consumers when qualifying a wire contract.
- Keep authoring and source resolution with their owners.
  Pass a finalized representation into the runtime and keep local values in ordinary Rust types until they cross a serialization boundary.
- Use typed errors when callers can respond differently and preserve context at I/O and ownership boundaries.
  Match fallible values directly.
  Where an invariant justifies a panicking extraction, prefer `expect` with meaningful context.
  Reserve production panics for fatal invariants.
  Treat poisoned state as unavailable and design lifecycle recovery independently of panic unwinding.

## Lifecycle, time, and hardware

- Give each task an owner, completion policy, and cancellation or join path.
  Roll back partial initialization and surface unexpected completion of a critical task.
  Converge shutdown on one cleanup path and report teardown failures.
- Keep blocking I/O off async executors and timing-sensitive state-transition paths.
  Release synchronous locks before awaiting.
  State the overflow and shutdown behavior of bounded queues.
- Keep logical time, wall time, and device time distinct.
  Preserve the capture time and provenance of observations.
- Report hardware observations only when measured.
  Fail explicitly for missing or unsupported hardware and fail closed when safety-relevant inputs are stale or missing.
  Attempt each independent cleanup action and report its failures.
  Keep simulator and fixture data out of deployed control paths.

## Crates and release

- Put each package with the subsystem it owns and declare its direct dependencies.
  Keep target-specific code at the platform boundary.
  Gate genuine optional capabilities at whole-module boundaries when practical.
  Check dependency direction with Cargo metadata.
- Keep local crates on path dependencies and follow the [publication policy](AGENTS.md#publication-policy).
  Use committed lockfiles and `--locked` for CI and release qualification.
  Ordinary development can update the lockfile when resolution needs to change.

## Testing and review

- Reproduce defects through the real workflow as closely as practical.
  Preserve focused deterministic regressions alongside the implementation.
- Keep unit tests in the same Rust file as the code they exercise, inside a `#[cfg(test)]` module.
  Keep private helpers and test-only accessors private or test-gated.
- Put integration tests in the owning crate's `tests/` directory.
  Exercise a library through its supported API and a binary through the launched process, input, exit status, output, and resulting files.
  Use `CARGO_BIN_EXE_<bin>` when Cargo builds the binary under test.
  Keep shared test infrastructure in test code and fixtures in disposable copies.
  Avoid source inclusion and visibility changes made solely for integration tests.
- Follow the [Studio platform and testing policy](studio/docs/TESTING.md) for offscreen UI tests and manual review of native workflows.
  Keep physical-device qualification distinct from automation of desktop input.
- Test meaningful application behavior with owned fixtures.
  Leave third-party behavior to its own tests and avoid regressions that merely assert historical names or retired fields are absent.
- Review the full diff and the real consumers.
  Verify changed behavior at the highest practical tier and report what was actually verified.
  Treat relevant test failures, lint failures, and flakes as defects.
- Run applicable formatting, compilation, Clippy, tests, rustdoc, dependency checks, and `git diff --check`.
  Keep `CHANGELOG.md` and generated files under their owning tooling.

## Documentation

- Explain non-obvious invariants, safety conditions, and reasons in comments.
  Document public preconditions, outcomes, and failures from the caller's perspective.
- Put each complete sentence on its own line in long Markdown documents.
