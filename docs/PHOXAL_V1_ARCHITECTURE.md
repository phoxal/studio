# Phoxal Studio v1: definitive architecture

- **Architecture baseline:** 2026-11-30
- **Status:** Approved architecture
- **Audience:** Phoxal maintainers, implementing agents, SDK developers and Studio designers

## 0. How to use this specification

This specification records the approved v1 architecture for Studio.
The [implementation plan](IMPLEMENTATION.md) tracks code, migration and qualification.
The [Workbench guide](WORKBENCH.md) records the approved interaction design.

MUST denotes a requirement.
SHOULD denotes a preferred implementation direction that can be changed with evidence.
Illustrative paths, API names and examples are not frozen syntax.
Do not introduce compatibility layers solely to retain pre-v1 abstractions.
Prefer a small coherent cutover, migrate consumers and fixtures, then delete obsolete paths.
Retain useful qualification evidence even when its original implementation is replaced.
Do not create a crate, trait, registry or service merely because a responsibility has a name in this document.

The [North Star](https://phoxal.com/#north-star) remains the long-term direction for dependable robots that improve through evaluated experience while preserving human authority, observability and recovery.
This specification narrows the first product milestone rather than changing that goal.
Studio and its CLI live in this repository.
The [Studio architecture](ARCHITECTURE.md#repository-ownership) defines the boundaries with the portable SDK, Library and Examples.

## 1. Product promise and scope

Phoxal Studio is a local, native robotics engineering application.
A human developer or an external AI agent can turn a robot objective into a mechanically editable design, compose reusable hardware and Rust application logic, simulate the resulting robot, test it on physical hardware, improve it and preserve a named release.

The complete v1 journey follows this sequence.

1. Discover and reuse Components, Behaviors and Scenes.
2. Design missing physical parts and assemble them into a System.
3. Connect hardware resources and typed application ports.
   Derive settings from existing design information where appropriate.
4. Simulate using the same application logic intended for hardware.
   Validate through repeatable Scenarios.
5. Derive the bill of materials and export manufacturable geometry.
6. Build and explicitly test on the intended physical Host.
   Inspect actual behavior and refine the design or model.
7. Preserve the selected tested System as a portable release.

Every essential engineering operation is available manually and through the self-documenting CLI.
AI is a primary engineering use case, not an obligatory runtime dependency.
V1 has no integrated AI chat, MCP server, model provider, token accounting, AI subscription service or external agent installation requirement.
Users may use their own Codex, Claude Code or other CLI-capable agents.
Manual engineering remains fully supported.

Studio is an engineering product, not a production fleet manager.
A physical development test is not a production deployment.
Production Units, Fleet, operators, release channels, coordinated updates and remote operational management are separate future responsibilities.
Do not implement them in a Project as placeholders.

The initial desktop qualification target is macOS.
Keep shared engineering code portable.
Desktop Linux and Windows qualification follows later.
Initial physical targets are the actual Raspberry Pi 2B Rev 1.1 and Jetson Orin Nano Super configurations in section 11.
Do not claim untested target support.

## 2. Domain model, identity and ownership

| Concept | Authoritative responsibility | Cardinality / boundary |
| --- | --- | --- |
| Project | Engineering workspace, local definitions, dependency selection | Zero or one owned primary System |
| System | Application purpose, physical assembly, connectivity, software composition | One logical Host when executable; no child Systems in v1 |
| Component | Reusable physical part, mechanism or mechanical assembly | Integrated or composite form |
| Solid | Geometry, material and mass properties | Owned by an integrated Component |
| Joint | Relative mechanical movement and constraints | Between Solids inside an integrated Component |
| Capability | Physical functionality, modeled characteristics and simulation behavior | Typed, owned by the physical Component |
| Interface | Physical connection point / resource topology | Owned by the Component |
| Driver | Application-facing hardware contract and implementation | Optional, owned by integrated Component |
| Behavior | Reusable application logic and private runtime state | Independent Rust package; zero or more occurrences in System |
| Controller | System public application contract and optional logic | Zero or one per System |
| Host | Physical computing capability and target environment | One admitted logical Host per executable System |
| Scene | Reusable physical environment and independently placed participants | Independent reusable definition |
| Scenario | System-specific experiment and acceptance criteria | Belongs to the primary System; references Scene |
| Run | Captured execution, clock, authority, state, faults and observations | Runtime object, not an authored definition |
| Release | Named immutable portable snapshot of tested System artifacts | Distinct from Git tag and development builds |

A Component provides physical functionality.
A System uses it to accomplish a purpose.
A vendor computer embedded in a purchased arm does not automatically constitute a Phoxal Host.
A Host runs Phoxal application software.
A passive bracket, chassis, bearing or hinge is a valid Component with no required Driver, interface, capability or code.
A Project can be used to develop Components or Behaviors before it has a System.
An incomplete System may be authored and saved before a Host is chosen.
Executable preparation requires a resolved Host or an explicitly selected virtual development target for applicable preview/testing.
Do not silently admit an unspecified physical target.

Distinguish **definition**, **occurrence** and **runtime instance**.
Definitions are reusable.
Occurrences own placement and instance-specific configuration in their containing composition.
Runtime instances own mutable execution state, never mutate their authored definition and are isolated from other occurrences of the same definition.
Names are display labels.
References use stable IDs.
A nested occurrence address includes the complete occurrence path and local endpoint identity.
Runtime handles include the execution identity/generation and reject stale references.

Local edits do not require incrementing a version.
Published definition UID/version pairs are immutable, with provenance and exact source identity.
A Project is not a Git repository: multiple Projects can coexist in one monorepo, without a new Phoxal workspace abstraction.
Separate checkouts of the same Project UID are distinct local sessions.

## 3. Mechanical composition and CAD

### 3.1 Integrated and composite Components

Integrated and composite are forms of one Component concept, not separate user-facing domain hierarchies.
An integrated Component owns its Solids, internal Joints, optional capabilities, interfaces and optional Driver package.
It can be a single 3D-printed bracket or a purchased articulated arm.
A composite Component owns occurrences of other Components, rigid attachments and a reference frame.
It may contain other composite Components.
Reject recursive dependency cycles and bound resolution of malformed or excessively large inputs.

Composite Components are mechanically hierarchical but transparent to the containing System's hardware/software integration.
They introduce no Controller, Behaviors, private execution boundary or dedicated Driver wrapping their constituent Drivers.
The System configures constituent Drivers and connects their actual interfaces and public ports through stable occurrence addresses.
The composite's authored mechanical references remain local to the composite.
Multiple occurrences expand independently.
V1 does not require reusable wiring templates or software composition templates.

An integrated commercial arm can model internal Joints and actuation while exposing a vendor-level motion API only.
Internal capabilities do not automatically become public application ports.
Its hardware implementation calls the supported vendor interface, and its custom simulation implementation reproduces that same contract within documented fidelity limits.
A homemade composite arm instead reuses actuator, bearing and printed-part Components.
Its individual Drivers execute on the containing System's Host.
Arm control belongs to a reusable Behavior in the System.
Both arms may be imported as complete Components.

A System contains Component occurrences and rigid attachments, not local Solids or Joints and not child Systems.
Choose the primary body by stable Solid reference within an occurrence.
A rigid attachment can target the moving Solid of a motor or other mechanism.
No automatic weld from proximity or overlap.
An unambiguous deliberate placement may propose attachment endpoints.
The resulting persisted body relationship is explicit.
The relative transform is authoritative.
Avoid two independently editable transforms for the same placement constraint.
Changing the primary body must preserve placement.
Gaps and interference are advisory when an attachment is otherwise valid.
Invalid or disconnected execution assemblies are diagnosed before Run preparation.
Temporary disconnected placements remain valid editing drafts.

### 3.2 In-context Component design

From System assembly, Add Component allows local or Library reuse and Create/Design your own.
The latter opens the Component editor with the parent assembly available as read-only reference geometry.
Additional Components or Systems can be loaded as temporary references.
The active definition is visually distinct from reference geometry.
Users and agents can measure, inspect, snap and copy coordinates, dimensions or planes into the active part's local coordinate frame.
Reference geometry is not a persistent associative dependency or simulation participant.
It is not saved as part of the new Component.
Reopening a part in an assembly may reconstruct that context from the occurrence.

Completing in-context creation commits the new definition and placed occurrence as one authoring operation.
Cancelling leaves no accidental local definition, occurrence or attachment.
Placement and mechanical attachment remain distinct.
The user or agent may insert a bracket between an existing chassis and motor without changing the intended motor pose.
Qualify creating one bracket and two occurrences fitting two motors.
Confirm identical geometry really fits both (do not assume mirror equivalence).
Verify clearances, exact attachment endpoints and BOM quantities.

### 3.3 CAD contract

Integrated Components own their Sketches directly, with stable identities for Sketches and selectable closed profiles.
A Sketch can be authored, finished, saved and reopened independently of any Solid.
Create a Sketch on a chosen plane, draw and edit its geometry, then finish the Sketch and select a profile for a modeling operation.
Solids own their ordered feature histories and refer to Component Sketches by identity, with no duplicated editable profile.
Resolving the Sketch reference yields the geometry recipe for the Solid's worker request.
Each feature keeps the reference frame established when it binds to the Sketch so ordinary placement of the Solid remains independent.
Changing a shared Sketch re-evaluates every dependent Solid together and reports any feature that cannot regenerate before authoring the change.
Choose or remove Sketches in the Component's Structure, with the active scope and common CAD operations visible in the contextual command bar.
Primitive shortcuts produce ordinary parametric features.
The native CAD toolset covers the following operations.

- Dimension-driven sketches on principal planes, planar faces and custom planes, with lines, polylines, rectangles, polygons, circles, arcs, construction geometry, snapping, shared endpoints, numeric dimensions and multiple closed profiles.
- Local named parameters with unit-aware expressions, editable sketch elements and editable feature history.
- Extrude, revolve, Boolean union/cut/intersection, through/blind holes, linear/circular patterns, mirror, constant-radius fillets, chamfers and shell.
- Solid/face/edge/vertex/profile selection, hover preselection, multi-selection, filters, explicit removal of selected elements and operation preview.
  One feature may reference multiple selected edges.
  Validate the whole selection before applying it.
- Edit, suppress, remove and undo/redo features.
  Stable references use feature provenance and geometric selectors rather than transient triangle or edge indices.
  Missing or ambiguous references fail explicitly.
  Never silently attach an operation to the nearest unrelated edge.
- Exact geometry measurement, mass/COM/inertia, clearance and interference inspection.
  Automatic mass uses valid closed geometry and material density.
  Manual mass/inertia is supported for measured or manufacturer-specified parts.
  Geometry replacement recalculates auto values and flags manual values for review.
- Section Analysis for a Component or assembled System, with one active plane chosen from XY, XZ, YZ or a planar face.
  Move the plane with a viewport handle or an exact offset, flip the visible side, and distinguish cut caps from ordinary surfaces.
  The section is a Design view state and leaves authored geometry, feature history, mass, collisions, exports, and simulated camera images unchanged.
  Section caps are inspection surfaces and cannot become CAD feature references.
- Author individual Solid appearance and explicit color overrides for imported geometry using the existing visual material boundary.
  A Color by Component view helps distinguish occurrences in a complex assembly without editing their Solid appearance or physics materials.
- STEP import/export and explicit replacement of external geometry.
  Preserve identity, material, frame and attachments where valid.
  Imported STEP becomes a local base feature.
  Do not claim to reconstruct a vendor's native parametric history.
  GLB and other supported meshes remain useful for visual geometry with honest collision limitations.
- STL and 3MF export with validated dimensions and units.
  Preserve individual manufacturable part boundaries and assembly placements for STEP exchange.
  Qualify in an independent slicer and eventually against a measured print.

OCCT (Open Cascade) is the isolated computational geometry worker.
Rust owns authoring, transactions, model data, reference resolution policy, evaluation scheduling and results.
Do not introduce Python or a second production CAD kernel.
Bound input/output, runtime and memory.
Support cancellation, crash recovery and retained editable drafts.
CAD evaluation occurs during authoring/preparation, never inside the physics step.
Address redistribution/license compliance for the OCCT worker and imported assets.

A complete sketch constraint solver, cross-definition associative features, advanced sweep/loft/surface tools, CAM and stress analysis are not v1 requirements.
This must not be used as justification for omitting basic sketch editing, edge selection or parametric finishing.

### 3.4 Physical lowering

Consolidate compatible rigidly connected Solids into a minimal equivalent solver-body representation.
Preserve total mass, center of mass, inertia (including parallel-axis effects), local poses, material-specific colliders, visual/sensor geometry, capabilities and Joints.
Do not Boolean-union authored CAD or remove collision geometry merely because the editor hides it.
If a connection has dynamics incompatible with exact consolidation, retain the correct constraint rather than silently altering physics.
Qualify equivalence under loaded full-robot conditions before making it default.
Keep torque-impulse actuator.
Speed/power limiting and work accounting must use the appropriate effective inertia and actual applied response.
Do not tune individual motors to conceal solver/integration defects.

## 4. Application composition and SDK

### 4.1 Rust contracts

Rust and Cargo are the authoring/dependency foundations.
The portable SDK owns typed quantities, payloads, ports, configuration, capabilities, time and execution-facing contracts.
It must not depend on Studio, XML, Bevy, Rapier, OCCT, VM management or Zenoh APIs.
Standard capability types are preferred where semantics are shared.
Add standard types based on actual reusable Components and Behaviors, not speculative completeness.

Behavior and Controller authors declare ports and settings in Rust.
A payload macro (`#[phoxal::payload]`) supplies typed serialization and structural metadata.
Port/configuration derives are the preferred ergonomics, subject to compiler/IDE qualification.
Constructors receive concrete validated ports/settings and may be fallible.
Construct once per execution/reset, never to inspect metadata.
Periodic callbacks (`#[phoxal::step(hz = ...)]`) and admitted input callbacks (`#[phoxal::on(...)]`) use ordinary Rust, synchronous or asynchronous.
Preserve normal IDE navigation, tests and compilation.
Avoid user-authored `cfg` switches for simulation/hardware, generated composition-specific clients, runtime registration boilerplate and separate transport vocabulary.

Independently authored payloads may connect if their wire schemas are compatible AND their semantic compatibility is explicitly confirmed.
Confirmations are tied to endpoint/contract identity and invalidated on incompatible change.
Equal byte layout is not sufficient: units, frames, meaning and validity matter.
Use an ordinary Behavior to transform incompatible payloads, not an Adapter entity.
Incompatible SDK versions in one build must be diagnosed rather than bridged silently.
Support nested structs, enums, collections, strings and bounded binary/frame buffers.

### 4.2 Communication semantics

| Primitive | Meaning | Delivery |
| --- | --- | --- |
| Command | Request an action, either discrete or continuous as specified by contract | One producer per input, one destination per output; bounded; deadline and authority; no replay on reconnect |
| State | Latest observation or condition | One producer per input; output fan-out; freshness/expiry; unavailable or stale explicit; only fresh state restored on reconnect |
| Event | Discrete occurrence | One producer per input; output fan-out; bounded queues, ordered admitted events, observable overflow; no reconnect replay |

Commands distinguish staging, delivery, acceptance, execution and physical completion.
A successful send only establishes the documented admission stage.
Continuous commands expire and superseded requests cannot return.
Forwarded commands preserve original authority, mode, generation and deadline.
Discrete commands have explicit completion semantics.
Use State/Event and operation IDs where correlation is required.
No separate generic request-response/RPC/action framework for user application composition.
Internal management and resource transactions may have their own necessary request/reply mechanism.
This exclusion is not a prohibition on ordinary implementation functions or management acknowledgements.

Multiple command sources require explicit arbitration in an ordinary Behavior or Controller.
No implicit command broadcasting, multiple writers to one input, unbounded queues or silent drop.
Local communication may be direct in-process.
Transport-independent semantics apply equally to future remote execution.
Zenoh remains internal.
Keep application, bulk image and management traffic sufficiently isolated that saturation cannot starve supervision.
Every execution generation rejects old commands/results.
Observe faults and delivery gaps.

### 4.3 Driver and Controller boundaries

A Driver is a software package owned by an integrated Component.
Root shared API package and optional workspace members `hardware/` and `simulation/` depend on the shared API, not each other.
Select appropriate implementation packages at application build.
The simulation application must not compile hardware-only dependencies.
The hardware application must not silently substitute simulated providers.
Ordinary built-in capability models can expose standard simulated contracts before hardware implementation exists.
Physical preparation blocks missing required implementations.

A Component author maps its public Driver endpoints to physical capabilities.
Standard server/client port groups can avoid duplicating standard contract definitions.
Custom Rust ports are permitted.
Built-in and custom simulation providers may coexist.
Each endpoint has exactly one authoritative provider.
Custom simulation code accesses admitted typed virtual capabilities, not arbitrary physics internals.
It executes under bounded logical-time scheduling and isolation.
Its exact worker/process placement is a qualification decision, not an extra logical Host.
Vendor-level simulation APIs must approximate actual supported commands, failure semantics and timings.

Hardware Drivers use typed resources declared in Rust (for example a serial bus) and mapped to the authored physical interface.
Share the underlying bus broker for multiple addressed devices.
Serialize bus transactions and prevent conflicting OS resource ownership.
Drivers expose truthful measurements, not forced simulated getter values.
Device-specific verification is optional and distinct from actuating functional tests.
Controller is optional and may be purely declarative (forwarding existing public ports) or executable.
Executable Controller and Behavior share execution machinery.
A Controller-only LED System is valid.
An autonomous Behavior-only LED System is also valid.
A declarative Controller adds no executable program just to satisfy a schema.

### 4.4 Configuration and design-linked values

Schemas belong to Rust.
Authored XML stores instance values, defaults where appropriate and explicit source bindings, not a redundant field schema.
The System owns occurrence-specific Driver settings, Behavior settings and physical/application connections, including constituent occurrences of composite Components.
No generic recursive property overrides, nested System configuration forwarding or Host inheritance.

Derive information already expressed in the design.
A Behavior remains independent of CAD and Project introspection.
Preparation supplies concrete typed values to its constructor.
Support literal settings, declared defaults, named design parameter links and explicit assembly measurements.
Use differential drive and odometry with linked wheel radius and track width for initial qualification.
Store stable references, resolve units and reevaluate on preparation.
Stale, ambiguous or invalid measurements block execution.
Preserve manual override of effective values where physical calibration differs from ideal geometry (for example skid-steer effective track width).
Do not infer wheel geometry from arbitrary bounding boxes, confuse geometric and effective rolling radii, or require a generic expression language for arbitrary System configuration.
Full automatic selection of appropriate measurements from port connections is future functionality.

### 4.5 Physical connectivity

The System owns USB, GPIO, Ethernet, serial/RS485 and other necessary interface connections between actual Component occurrences, including hubs and adapters modeled as Components.
Implement interface types needed by supported reference robots.
Validate compatible resources, port counts, bus addressing, duplicate allocations and reachability from the single logical Host.
Connections remain authored in simulation for resource and construction validation, without emulating electrical signals or network packets.
Simulated resource failures must be reflected in availability where supported.
No PCB design, detailed wiring/circuit simulation or cross-System bus sharing in v1.

## 5. Scene, Scenario and Run

A Scene describes reusable environment geometry, materials, lighting, conditions and independently placed Component/System participants.
It must not hardcode the importing Project's primary System.
A Scenario belongs to the primary System.
It references a Scene and explicitly identifies/places the subject occurrence, initial conditions, seeds, interventions, acceptance assertions, metrics and duration.
Free simulation works without a Scenario.
Its setup provides a primary System placement when needed.
It is not a second System definition.

Independent Systems may coexist and physically interact in one Scene, with independent runtime state and one logical Host each.
Each resolves its own dependency context.
Local external Systems resolve from explicit Project paths and saved source (not another session's unsaved drafts).
Published ones resolve from exact immutable Library references.
No nested Systems, cross-System application communication or dynamic launch of active Systems/Hosts in v1.
Passive physical interventions, repositioning, spawning/removing passive objects and modeled failures can support tests.
Spawned handles have stable runtime identity and expire on removal/reset.
Do not add a general dynamic resource orchestration framework.

Scenario Rust programs are finite, asynchronous logical-time experiments.
They can wait, observe independently, assert within/for a duration, introduce permitted physical stimuli and use explicitly authorized public Controller ports.
No privileged access to private application state, sensor value fabrication or command writer bypass.
A simulated button press is a physical stimulus yielding the same logical input contract as the actual button.
Assertions distinguish a reported success event from ground truth (object is actually in container).
Seeds support sequential repeatable batches, not distributed experiment scheduling.
Bound the experiment and distinguish logical timeout, execution error and explicit cancellation.

A Run captures validated effective definitions, geometry, settings, dependencies, build inputs and initial conditions.
It owns clock, world, runtime instances, authority, faults and observation state.
Authored changes cannot silently mutate it.
Reset starts fresh runtime state from the same capture.
Restart from current design prepares new inputs.
Preparation failure does not corrupt an existing working capture.
Render frequency and observation must not determine execution time.
Realtime/Fast changes pacing only.
Pause and step obey logical boundaries.
Navigation in a paused scene is harmless.
Physical manipulation follows explicit controlled intervention rules.

Current Scenario results show passed/failed/error/timeout/cancelled, assertions, metrics, seeds, diagnostic excerpts and freshness (current/outdated).
Expose relevant final state and failure time.
No persistent result history, recording, historical seeking or replay.
Explicit report/data/image export is supported and is not a recording subsystem.

## 6. Simulation fidelity and power

Use Bevy/Rapier as the one production rendering/rigid-body simulation path.
Physics integration owns forces, constraints, contacts and world truth.
Component models determine how actual hardware responds and measures.
Application code consumes modeled measurements and commands, never privileged ground truth.
Scenario and read-only inspection tools may access ground truth explicitly.
Keep rendering, physics and sensor production native on workstation.
Do not run them inside the application Linux guest.

Capability models have typed, physically meaningful parameters relevant to their kind.
Reuse actual hardware characteristics directly when appropriate rather than entering values twice.
Separate simulation calibration from real hardware operating settings and safety limits.
Shared operating configuration (such as camera resolution/frame rate) resolves once for both implementations.
Simulation failure/unsupported behavior must be visible.
Do not introduce a generic realism multiplier.
Document model assumptions and supported ranges.

| Domain | V1 fidelity requirement |
| --- | --- |
| Physics | Qualified gravity, mass/inertia, Joints, rigid compounds, contact/friction and timestep integration |
| Rotational/linear actuation | Apply bounded physical forces/torques; supported torque/force, velocity and position modes; response, load, speed, travel and power limits; distinguish braking, holding and power removal |
| Sensors | Logical-time sampling, appropriate range, resolution, bias/noise, latency, validity and freshness; deterministic seeded approximations where meaningful |
| RGB/depth | Actual delivered frames, intrinsics, resolution/frame rate, appropriate exposure/distortion, depth convention, range, disparity-dependent uncertainty, invalid pixels and alignment |
| Vacuum grip | Contact-conditioned engagement, bounded holding force, engagement/release latency and failure under excess load; documented leakage/surface limitations |
| Battery/energy | One optional Battery capability supply per System, capability-level consumption models and bounded energy accounting |

No actuator may simply overwrite physical state to make a requested velocity true.
Expose only control modes the physical contract supports.
The generalized suction model is not CFD or validated holding performance on arbitrary materials.
Preserve a capability/model boundary for future CFD without creating fluid infrastructure now.

Camera payloads must include width, height, stride, pixel format, capture time, frame identity, intrinsics, coordinate frame, depth units/convention, invalid-value representation and synchronization identity where applicable.
Preserve measurement time in derived perception results.
Store camera payloads in bounded, immutable buffers that consumers can share.
Limit the size of each transfer.
Observers cannot block execution.
Stereo depth is not just a perfect depth buffer plus constant noise: approximate range-dependent error, disparity quantization and occlusion-related invalidity.
Qualify against known targets before claiming accuracy.
A vendor-equivalent stereo matching pipeline is deferred.
Camera preview shows the actual frame delivered to the application.
Ideal depth is a separate diagnostic.

Each Battery is an ordinary Component capability with capacity, discharge, power constraints and optional physical BMS Driver.
For v1, automatically associate a System's modeled consumers with its single optional supply.
Without a Battery, explicitly unmodeled external power can support simulation, with charge/range unavailable.
Model actuator electrical consumption including idle/holding losses where applicable, not just mechanical power.
Avoid double-counting consumption in composite assemblies and supply loss accounting.
Battery capability owns battery state/statistics.
System derives total consumption, energy, mass and other supported statistics.
Distinguish physical measured, estimated and unavailable values.
Multiple supplies, electrical networks, detailed regeneration and thermal physics are deferred.

Physical engine qualification and Component qualification are different.
Compare analytical or independently measured gravity, torque/inertia, pendulum, traction/braking, contact and work/energy cases first.
Then qualify the Component against its actual measured hardware in documented operating conditions.
Do not equate simulation success, matching traces or manufacturer specifications with qualified real-world forces or sensor behavior.
Manual model calibration is supported in v1.
Integrated live comparison, parameter optimization, learning and CFD are future.
Candidate model improvements must be validated, not silently modify deployed behavior.

## 7. Execution, safety and observation

Resolve -> validate -> prepare -> build -> initialize -> ready -> explicitly activate -> execute -> revoke/stop -> release.
Loading/editing a definition does not open hardware.
Initialization does not grant actuation.
Partial initialization failure cleans up resources and leaves a known non-actuating state.
Runtime authority, scheduling, time, faults and transitions have explicit owners.
Callback output admission is bounded and checked against deadlines and generation.

Serialize callbacks that mutate the same instance.
Independent instances can execute concurrently.
Async callbacks must genuinely yield.
Do not use a one-shot noop poll or indefinite blocking wait as an async executor.
Distinguish async cancellation from stopping arbitrary blocking native code.
Use isolation, watchdog and recovery appropriate to failure risk.
Simulation uses logical time.
Physical runtime uses monotonic execution time.
Tests explicitly advance time.
Do not claim that arbitrary external libraries using wall clocks are deterministic.
Late results are rejected, stop/management remains available under data saturation and stale execution generations cannot regain authority.

Continuous actuation requires explicit fresh authority.
Discrete operations have capability-specific safety/completion semantics.
The physical safe state is hardware and load dependent (zero velocity is not universally safe, and removing power can drop a loaded arm).
Validate watchdog behavior and independent physical protections.
Simulated safety interactions can model a physical power cut and button input independently or together, with optional application handling.
V1 has no universal emergency-stop entity.
Report a software stop as a supervisory action.
Reserve emergency-stop certification claims for independently qualified physical protections on the actual hardware.
Power restoration/reconnect never replays old actuation or automatically rearms unsafe hardware.
Explicitly authorize physical tests, including independent autonomous operation if needed.
Losing observation alone is not losing autonomous authority.
Losing manual control expires its authority.
On reconnect report actual state, not restart automatically.

All execution is observable by default.
Live pose, capability values, typed internal/public ports, application logs, Host faults and statistics are read-only diagnostic access, not authority to command internal endpoints.
Bounded recent buffers have explicit eviction/drop indicators.
Loss of observation must not affect simulation or application semantics.
Distinguish physical truth, measured sensor values, requested targets, admitted/applied effects and inferred quantities.
Preserve timestamps, endpoint/occurrence identity, generation, freshness, source and validity.
Avoid fabricating missing measurements.
Use native live charts and diagnostics and exclude the obsolete Rerun recording and replay dependency.
Retain bounded current observations after stop if useful.
Export selected numerical data, reports and camera frames on explicit request.
No persistent recorder, replay workspace, historical trace database or always-on Host recording in v1.

## 8. Project and Library

### 8.1 Project layout

Suggested ordinary source organization (not a fixed parser schema):

```text
robot/
  project.xml
  system.xml
  components/
    bracket/component.xml
    camera/component.xml
    camera/driver/Cargo.toml
    camera/driver/hardware/
    camera/driver/simulation/
  behaviors/
  controller/
  scenes/
  scenarios/
  .phoxal/locks/
  .phoxal/cache/
  .phoxal/releases/
```

Project root is the engineering entry, with at most one owned System and no `systems/` directory for unrelated local Systems.
Controller and Scenarios are owned by that System regardless of their source paths.
The Project owns reusable local Components and Behaviors, Scenes and dependency pins.
No mandatory Project-wide Cargo workspace.
Independent packages remain testable with ordinary Cargo.
A Driver's own workspace is permitted.
Keep authored definitions and dependency locks in Git.
Ignore generated caches and credentials.
Save, commit, build and release are distinct operations.
Ordinary Git handles history.
Basic Studio integration is sufficient, not a Git client replacement.

### 8.2 Library distribution and selection

Library categories are Components, Behaviors, Systems and Scenes.
No independent Scenario catalog, Driver catalog, Controller catalog or Solid catalog.
A complete published System can include its own Controller and Scenarios.
Material presets are useful reusable data, not a new required authored entity.
Maintain one separate `phoxal/library` Git repository with ordinary tagged releases.
During migration the checkout-local Library is an acceptable development source.
Download the complete tagged snapshot, not all Git history, on demand.
Store immutable snapshots in the global read-only cache, searchable locally.
No remote catalog API, per-element archives, semantic search service or user publication interface.
Publication is a maintainer Git workflow.

Pin **one Library snapshot per Project**, by exact tag/commit, and resolve referenced stable UIDs in that snapshot.
Preserve individual definition UID/version and immutable version provenance so future per-element version selection can be migrated by reading the exact old snapshot.
Reject changed content under an existing published UID/version.
Never substitute latest for missing content.
Update a Project pin deliberately and validate affected references and compatibility before committing.
V1 has no automatic upgrade from refreshing the cache.
External Systems resolve their own Project contexts, including their own pinned snapshots.
Preserve the resolved definition identity and provenance independently of the v1 snapshot selection mechanism.
A future individual-version resolver should not require rewriting composition or runtime semantics.

Recursive composite dependencies resolve automatically, sharing definitions but expanding independent occurrences.
Validate missing assets, cycles, UID/version integrity and SDK compatibility.
Cargo resolves ordinary software dependencies, not Phoxal.
Browsing Library definitions does not execute code.
Available metadata and docs support discovery.
Derive full typed contract metadata from Rust in the controlled build environment.
Do not maintain a duplicate hand-authored schema.
Use the [managed build boundary](#11-managed-environments-and-initial-target-support) for every path that processes Project-supplied Rust, including contracts and validation checks for Library packages.

Local customization creates an editable Project-owned definition with a new UID and `from-uid`/`from-version` provenance.
Keep original unchanged, allow explicit replacement of selected/all occurrences.
Retain exact child references unless deliberately customizing them.
Do not recursively copy every dependency.
Users can develop and reuse local parts and packages without publishing them.
A published System can be added as an independent Scene participant or used to create a new editable Project with new System identity and provenance.
Release dependency closure must account for external System references and their own snapshot contexts.

### 8.3 BOM and reuse

Derive a System BOM, not a second authored parts list.
Use minimal procurement classification (purchased/manufactured/assembly/unspecified), quantity, optional manufacturer, part number, material and product URL.
Expand composite assemblies recursively.
Count integrated purchased mechanisms as whole items, not their internal Solids.
Count occurrences, not definitions.
Show the BOM on the System page and expose CSV/JSON and manufacturing exports through the CLI.
No prices, supplier marketplace, inventory or purchasing automation.

A Behavior should be selected, configured and connected without modifying its code.
Discover candidate matches by typed contracts, descriptions and capabilities.
Compatible types do not prove correct left/right or semantic mapping.
Suggest and explicitly resolve ambiguity.
Qualify reuse of differential drive, odometry, perception and motion-control Behaviors on genuinely different assemblies.
If routine reuse requires framework edits or duplicated source, fix the abstraction rather than creating one-off examples.

## 9. Studio and CLI ownership

The native Studio executable and its CLI use the same authoritative engineering operations, validation and document session.
CLI is not a second parser/editor/runtime.
Use domain-oriented command families for Project, Library, Component/Solid/feature, System/occurrence/attachment/interface/port, Behavior/settings, Controller, Scene, Scenario, Host, build, Run, viewport, release and Studio session.
Exact names may evolve.
The actual executable's generated `--help` is the discovery contract, including prerequisites, semantics, units, examples, side effects and diagnostics.
Do not require generated AGENTS.md files, MCP configuration or engine source inspection for an external agent to operate Phoxal.
Repository contributor guidance such as the repository's existing AGENTS.md remains distinct.

Project resolution uses the working directory or explicit `--project` and canonical checkout identity.
Support multiple open Projects.
No implicit foreground-window selection.
Exactly one writable document owner per checkout.
Private local IPC connects the CLI to the live session using Unix sockets on qualified macOS, with a portable platform boundary later.
V1 needs no external network port or persistent background daemon for local CLI use.
If live ownership is detected but IPC fails, mutation fails rather than bypassing ownership.
Live commands see unsaved document state.
Closed Project commands operate on saved source under exclusive lock.
Explicit external Rust edits are supported.
Detect relevant external changes and invalidate affected captures/builds.
Define a consistent save policy for execution (save or immutable capture of actual effective input, no ambiguity).
Do not overwrite unrelated unsaved changes.

Atomic operations and grouped JSON batches are shared with GUI transactions.
A grouped edit is one undo action.
Validate the complete batch before commit.
Allow incomplete semantic drafts to be saved.
Reject invalid operation/structural integrity and stale references, and enforce executable validity at preparation.
Use opaque state tokens to reject conflicting edits and stale execution controls, not user-facing revision management.
Dry-run evaluates without committing.
Journal filesystem saves and recover without overwriting newer changes.
External effects such as builds/physical execution are not rolled back by a document transaction.
Connected edits are immediately visible and participate in Undo/Redo.
Explicit save persists.
Headless successful edits persist via the same transaction machinery.

Support structured JSON output, consistent exit status, errors with codes and affected stable IDs, human-readable explanations, structured input and machine-readable complex operation schemas.
Separate stdout results from stderr progress/logs.
Long-running build/geometry/Scenario operations have bounded execution, cancellation and cleanup.
Headless finite runs are owned by the invoking process.
Interactive runs by the open Studio session.
Do not leave a cancelled headless operation running inadvertently.
Capture current viewport, independent requested view with selection/isolation/fit overlays, and actual camera images.
Independent capture preserves the user's camera and selection.
Support headless rendering on the qualified graphics backend.
Depth export preserves raw numeric representation and metadata.
Capture and observation do not advance a paused Run.
CLI hardware activation requires the same explicit authority as Studio.
Shell access or same-user IPC alone does not confer actuation permission.

Studio UX workstream defines visual tokens and interaction specs separately.
The Workbench has three activities **Design**, **Develop** and **Test**.
They share a persistent Project header and a left navigation rail.
The Workbench guide records physical development testing and release entry points along with workspace details still under refinement.
Distinguish workspace, selected definition and editing/live state.
Component design and System assembly have distinct contexts.
Physical connectivity and typed software connections have distinct engineering views.
Use contextual actions, synchronized selection and read-only live observations.
No universal entity tree masquerading as all workspaces.
Use an ordinary external Rust IDE for code editing.
V1 has no integrated IDE.
Design acceptance requires actual manual app review and reuse of shared controls, not just screenshots of mockups.

## 10. Build and artifact lifecycle

Cargo owns Rust dependency resolution and compilation.
Phoxal owns source resolution, engineering validation, generation of the application assembly and selection of the compatible execution environment.
Independent Behavior packages, Component Driver packages and optional Controller packages are ordinary Rust packages.
A Driver may have its own workspace.
A Project-wide Cargo workspace remains optional.
Do not publish first-party packages to crates.io.
Follow the repository's existing publication policy and use the Phoxal Git registry only when publication is authorized.

Generate one inspectable application package per System execution variant/target, with one native executable.
Generated code constructs instances, connects typed ports, supplies resolved settings/resources and starts the runtime.
It does not contain business logic or generate a second application-specific SDK.
Select the hardware implementation or simulation providers explicitly.
Built-in simulated models run in the appropriate simulation boundary.
V1 has no physical Driver activation during simulation.
Composite expansion creates independent constituent Driver instances in the same System application, not separate executable assemblies.
The generated app is not a required authored source file.

Native software dependencies are declared by the requiring Rust package, including Behavior, Controller, hardware and custom simulation packages, using Phoxal-specific Cargo metadata.
Declare common requirements in the APT table and environment-specific requirements in a matching target table.

```toml
[package.metadata.phoxal.requirements.apt]
builder = ["gperf"]
build = ["libusb-1.0-0-dev"]
runtime = ["libusb-1.0-0"]

[package.metadata.phoxal.requirements.apt.target.raspbian-trixie]
build = ["libusb-1.0-0-dev=2:1.0.28-1"]
```

Cargo ignores these custom fields.
Phoxal resolves and provisions them.
APT is the initial provider.
Select requirements from the actual resolved package/target graph, including relevant transitive requirements, not from every package present in the Project.
Do not include simulation-only or build-only packages in a physical runtime manifest.
Distinguish host-tool build dependencies from target libraries in cross-compilation.
The `builder` list places prerequisites of the package's build script on the builder architecture.
Provision the correct sysroot and prevent host library leakage.
Missing or incompatible requirements must be diagnosed.
The builder is not a general-purpose privileged shell provisioner for arbitrary authored scripts.

Maintain the effective Cargo lockfiles as persistent Project dependency state (simulation and hardware graphs can differ).
Generated applications, build intermediates, geometry products and cached environments are disposable.
Deleting a cache must not cause silent dependency upgrades.
Reuse compilation outputs when the effective compile inputs are unchanged.
Geometry or settings changes may require new preparation without recompiling unaffected code.
Resolve and capture inputs consistently before execution.
Do not mix mutable source states during a build.
Separate a source capture fingerprint, build identity (including dependency locks, target/toolchain/native requirements and generated inputs), and execution identity.
These are internal/diagnostic identities, not user-managed revisions.
Display **Current** or **Outdated** separately from passed/failed/not tested.
Invalidate only affected builds or results.
Do not retain an unlimited development candidate history.

## 11. Managed environments and initial target support

The workstation runs the native CAD/Bevy/Rapier engine.
Compile all Project-supplied code in a managed Linux builder VM, including local source, generated code and code from the Library.
Run Cargo metadata, checks, compilation, build scripts, procedural macros and contract discovery within the appropriate managed environment.
Run authored simulation and Scenario code in isolated Linux execution guests connected to the native world.
Remove Trusted Local and native workstation execution and fail closed when managed preparation is unavailable.
Physical tests execute the corresponding native target application on the authorized real Host.
The two applications share authored logic and contracts but select different providers.
A tested simulation executable is not a hardware executable.

Separate the builder from the simulation executor with verified base images and disposable writable state.
Transfer the minimum captured source and dependencies needed for each build.
Exclude workstation home directories, credentials, environment secrets and unrelated files.
Keep guest compiles and simulation offline, with controlled dependency acquisition as a separate step.
Scope mutable caches to their trust boundary.
First-party framework unit tests may run natively, and product integration tests that build or execute authored code use the managed path.

The initial qualification targets are deliberately limited to the two boards owned by the project maintainer:

| Target | Qualified environment reported by agent | Build path | Simulated application execution |
| --- | --- | --- | --- |
| Raspberry Pi 2 Model B Rev 1.1 (`a01041`) | Raspbian 13.6 Trixie, 32-bit armhf, glibc 2.41 | Managed ARM64 Linux builder, pinned ARM32 sysroot, `armv7-unknown-linux-gnueabihf` | ARM32 QEMU emulation |
| Jetson Orin Nano Super | Ubuntu 24.04.4 ARM64, glibc 2.39, Jetson Linux 39.2.0; full JetPack metapackage absent in tested install | Compatible Ubuntu 24.04 ARM64 builder; qualify NVIDIA-specific userspace against target | ARM64 Linux virtual guest, not an emulated NVIDIA GPU |

Use internal versioned target profiles describing supported OS/architecture, toolchain, native dependency sources/sysroot and virtual execution backend.
Profiles are maintained by Phoxal.
The Host Component is the engineer's configuration surface for the target operating system, CPU architecture and platform where required.
Library Hosts supply these values, and Phoxal resolves the matching target, toolchain and native libraries automatically.
The product workflow exposes preparation stages, download progress, cancellation and actionable errors.
Keep infrastructure details in Build Output and diagnostic reports.
Verify the actual physical target before transfer and activation.
Identical CPU architecture alone does not guarantee userspace, ABI, vendor SDK or accelerator compatibility.
Do not silently substitute CPU inference for required CUDA/TensorRT behavior or claim virtual GPU equivalence.
Physical qualification is required for native peripheral and accelerator functionality.

Use one shared Linux builder base per workstation CPU architecture, with target-specific toolchains and sysroots selected on demand.
Provide a separate image only where compatibility requires it.
Use the ARM64 builder for both initial profiles on Apple silicon and cross-compile the Pi application for ARM32.
Execute the compiled target inside the simulation guest with matching CPU execution where available and user-mode emulation when needed.
Apple silicon is the initial workstation platform for managed qualification.
Add other workstation backends behind the same managed environment contract when qualifying them.
The reported cold fixture took 8.1 s cross-built versus 6 min 24 s in QEMU.
Warm emulated build times were not measured.
Treat these as fixture evidence, not performance promises.
Pin and integrity-check small compressed headless base images.
Download on demand instead of embedding entire Linux images in Studio.
Cache base images globally, reuse prepared environments when target/requirements match, use copy-on-write where available.
No bespoke differential image updater in v1.
Provisioning may install additional packages in the managed environment.
Do not silently update toolchains/base images on Play.
Phoxal owns VM lifecycle, image selection and provisioning.

Initially use an isolated execution guest per executable simulated System occurrence.
Reuse compatible environments across executions without retaining prior application state, handles or authority.
Builder/executor guest reuse is permissible only if isolation and repeatability are qualified.
Measure startup, memory, incremental builds, camera throughput, management responsiveness and cancellation.
No general distributed VM orchestration requirement.
The earlier managed ARM64 VM and QEMU experiments established the direction.
The [implementation plan](IMPLEMENTATION.md#current-migration-checkpoint) records production Pi and Jetson simulation evidence and tracks the separate physical execution pipeline.

## 12. Physical development testing and phoxal-host

The physical loop is development testing of the current captured build, not release deployment.
No named version is required to test on hardware.
A development target binding maps the System's logical Host to a real authorized computer.
Retain persistent Host identity, connection trust and machine-specific physical resource bindings so the user does not repeat setup.
A Host can be reused across Projects but only one admitted hardware execution owns its resources at a time.
No formal Unit, Deployment or Fleet entity is needed.

The user installs a documented supported Linux OS and the lightweight native `phoxal-host` management service.
Studio does not automatically install or administer the physical OS in v1.
The Host service runs independently of any robot application and is reachable via authenticated Zenoh management.
Discovery is local and separate from trust.
Establish explicit first enrollment with a one-time authorization mechanism, per-endpoint keys/certificates and a clear local reset/re-enrollment path.
Use authenticated encrypted connections, scoped permissions and explicit identity verification.
Unauthenticated discovery does not authorize commands.
Credentials stay in secure local configuration, not authored source or releases.
Do not assume a specific cloud identity service.

`phoxal-host` owns the following management operations.

- Report persistent Host identity, OS/release, architecture, service/runtime version, compatible target, CPU/memory/storage and relevant device availability.
- Inspect installed runtime packages (name, version, architecture) against the hardware artifact's resolved requirements.
  Return missing/incompatible dependencies and actionable diagnostics.
  Studio/CLI display them and provide installation guidance.
  The user installs physical packages in v1.
  Package presence alone is not ABI or peripheral qualification.
- Receive, integrity-check and stage candidate artifacts and assets.
  Preserve the existing working artifact on failed preparation.
  Verify target compatibility and resource availability before initialization.
- Supervise application initialization, ready state, explicitly authorized activation, execution, fault reporting, controlled stop and resource release.
  Do not silently restart/rearm a failed robot.
- Keep management responsive under application failure or saturated camera/application traffic.
  Separate management from ordinary application and bulk data paths.
  A physical Host does not need Cargo, CAD, Bevy, Rapier or a compiler to execute the generated application.

The System owns physical topology.
Local development bindings own actual resource identifiers (USB serial identity, GPIO chip/line, serial device, network endpoint and applicable hardware calibration).
Prefer stable physical identifiers over enumeration order.
Discover compatible bindings, require confirmation for ambiguity, prevent conflicting resource ownership.
Driver verification may query identities/availability without unexpected actuation.
Distinguish supported and passed verification, absent/incompatible resources, unsupported verification and controlled functional testing.
Unknown is not success.
Initialization/verification must not be assumed safe merely because a function is named verify.

Run on hardware is a deliberate action that captures the current System, validates it, builds in the compatible managed environment, transfers and prepares the hardware artifact, initializes without authority, then grants authorized execution.
It can be exposed as one coherent workflow while preserving the actual safety boundaries.
The engineer can run an authorized physical test before a Scenario passes.
Investigating a simulation discrepancy may require physical measurements.
Revoke authority and safely stop on explicit stop, fault or expiry according to the contract and hardware.
Reconnection discovers actual state.
Never restore actuation automatically.
Authorized independent autonomous operation can continue without an observer.
Lost manual authority expires.
A network stop alone is not a substitute for independent protective measures or qualified local watchdogs.

Future Host administration (package installation, remote terminal, OS updates) requires separate administrative authorization.
Ordinary Controller access does not imply OS access.
Preserve the management boundary but do not implement those capabilities or a production deployment orchestrator now.

## 13. Named releases

A Phoxal release is an explicitly named, immutable, portable ZIP containing a frozen engineered System, not merely a Git tag.
Physical development and Scenarios use the current candidate.
The developer releases a selected prepared/tested candidate deliberately.
Creating a release does not silently rebuild its executables or select a newer source state.
Show current/outdated differences and actual qualification evidence.
If an artifact is missing, report that explicitly rather than claim the exact tested candidate was preserved.

Package the curated source closure (Project, System, local Components, Behaviors, optional Controller, Scenes and Scenarios), exact resolved Phoxal dependencies and external simulation participant sources where redistributable, selected simulation and hardware executables, necessary runtime assets, Cargo locks, build/target requirements, provenance and explicitly available qualification reports.
Use relative portable references, verify hashes and include required licenses.
Where redistribution is restricted, preserve exact recoverable references and disclose missing/offline limitations rather than claiming completeness.
Ordinary Cargo dependencies can remain locked references.
Full offline Rust dependency vendoring is not required in v1.
The release preserves the exact selected artifacts and identifies source/dependency inputs.
It is not a whole VM or universal Linux installation.

Exclude credentials, `.env` secrets, local physical bindings, `.git` history, temporary files, generated caches, guest disks and unrelated private data.
A release should reopen/inspect the engineered design and support derivative Project creation, with new identity and retained provenance as appropriate.
Preserve releases outside disposable caches.
Git tags and Phoxal releases are independent.
No remote artifact registry, publication service, production distribution or release channels in v1.
A release does not constitute unrestricted safety certification.

## 14. Testing and qualification policy

Separate testing the framework from testing a robot with the framework.
Use the closest appropriate test boundary.
No claims of physical readiness based solely on compilation, virtual execution or successful simulation.

| Level | Required evidence |
| --- | --- |
| Deterministic Rust unit tests | Directly controlled logic, contracts, geometry calculations, state transitions and time; no real services, sleeps, Tokio orchestration, tempdirs/filesystem, subprocesses or full engine initialization for ordinary unit logic |
| Focused integration tests | Actual boundary behavior: composition, typed ports, build, CAD worker, resource routing, CLI/Studio transactions and cancellation; use real product interfaces rather than source-shape tests |
| Scenario tests | Repeatable System-level objectives with independent ground truth, seeded conditions, structured failures and metrics |
| Physical qualification | Controlled hardware tests, measured results, documented environment/range/tolerance, safe recovery |
| End-to-end acceptance | Human and external-agent journeys using normal Studio/CLI; no engine modifications to pass the robot task |

Provide a small portable SDK test harness for ordinary Cargo tests using typed inputs/outputs and controlled time.
Exercise reuse unchanged across different motors/assemblies and simulation/hardware contracts, not just compilation in isolation.
Preserve relevant tests when they validate behavior.
Replace obsolete compatibility and source-shape tests.
Do not widen production interfaces solely for tests or import implementation source into integration suites.

Exercise missing and cyclic definitions, unsupported or conflicting resources, invalid or ambiguous geometry references, stale edits, and failed transactions.
Cover incompatible payloads, queue saturation and expiry, sensor unavailability, missed callback deadlines, late results, and generation changes.
Verify VM and worker failure and cancellation, missing native packages, failed hardware initialization, link loss, stale commands, stop and recovery.
Verify authority is not restored merely by restarting.
Test actual hardware stop/failure behavior under controlled safe conditions, not as an unattended CI side effect.

Component evidence distinguishes modeled (specification/design), simulation tested, hardware tested and physically qualified against documented measured conditions and tolerances.
These describe evidence, not a universal certification or mandatory publication gate.
A new model revision cannot automatically inherit old qualification.
Keep small reference measurement datasets and fixtures in normal engineering files, with provenance.
This is not a persistent recorder.
Establish analytical physics checks (free fall, pendulum, torque/inertia, rigid consolidation, loaded speed/power limits, traction, braking and work).
Qualify camera sampling/frames/depth validity and sensor latency.
Numerical thresholds must be based on representative measurements and intended use, not fabricated universal realism percentages.

Performance is a required acceptance dimension.
Measure representative CAD regeneration, import/export, idle/render frame time and CPU/GPU use, physics step cost and fast throughput, callback deadlines, camera frame delivery/drop/memory, CLI transactions, cold/warm build and guest startup.
Compare equivalent supported fixture/profile/hardware settings.
Retain durable regression fixtures and actual measurements.
Fast mode must not trade away physics timestep, sensor semantics or authority checks.
No promise of bitwise deterministic results across different CPUs, engines or toolchains.

Use layered CI (fast unit/format/lint/compile, focused integration and headless Scenarios, relevant target/physics/performance suites, controlled physical sessions).
Follow repository manual review policy on the actual macOS app at normal scale and supported minimum layout, including interaction, failure feedback and shared component reuse.
Offscreen tests complement rather than replace native manual UX testing.
Keep detailed layout decisions in the separate design workstream.

AI acceptance: provide an external agent with a clean Project and only the instruction to discover `phoxal-studio --help`, use existing Components/Behaviors, design missing parts, integrate and validate.
Test the reusable two-motor mounting bracket, editable CAD history, geometry-derived differential-drive settings, Scenario failure diagnosis, BOM and print exports.
Do not allow modifications to Phoxal internals or weakened acceptance criteria to make the demonstration pass.
Observe human intervention count, unnecessary duplicate code and command failures.
Improve engineering operations/help when the agent lacks information.
The result must remain manually editable and executable without AI.

## 15. Acceptance gates and milestone ordering

This is the architectural acceptance sequence, not the final repository migration plan.
The next implementation audit must identify existing working slices and cutover dependencies rather than assume all of these need building from scratch.

| Milestone | Demonstration and required evidence |
| --- | --- |
| M1 | Simple LED System: reuse Component, optional Behavior/Controller, simulate, build and explicitly operate physical LED with available Raspberry Pi or Jetson; qualify off-device build, native dependency checks, Host transfer/start/stop and observation. Use the hardware actually available; do not assume a purchased button or motor driver. |
| M2 | Composite mechanical assembly: in-context bracket, exact fit, reusable nested arm, two independent occurrences, stable endpoint resolution and printable export. |
| M3 | Mobile robot: reusable differential-drive/odometry Behaviors, motor and encoder models, design-linked settings, force/contact and energy tests. |
| M4 | RGB/depth perception: same typed camera contract, bounded transfer, non-ideal measurement model and Scenario validation. |
| M5 | External agent designs and integrates the actual street-cleaning System using CLI help, existing Library elements and editable parts; normal human Studio interaction remains available. |
| M6 | Engineering readiness: complete validated mechanical and simulated functional robot, BOM, manufacturing files, documented limitations and basic actual hardware execution. Review feasibility/clearance/loads before buying additional robot hardware. |
| M7 | Physical prototype qualification: purchase and manufacture after engineering readiness; test motors/encoders/camera, autonomous operation and controlled failures; calibrate Component models as needed. |
| M8 | First complete portable System release preserving tested artifacts and evidence. |

Gate A (engineering readiness) precedes additional hardware purchasing.
Gate B (physical qualification) requires real measurements and controlled physical operation with the intended hardware, not just simulated outputs.
Existing hardware is Raspberry Pi, Jetson, LEDs and a DC motor.
Suitable drive electronics, sensors and independent protections are prerequisites for any physical motor experiment.
The complete street-cleaning robot is the representative end-to-end acceptance workload, not a claim that the framework must implement all mission-specific logic.
Build in ordinary user workflows, not bespoke engine fixtures that bypass the product.
Test early at each vertical slice.
The architecture sets a product boundary and does not impose a time or cost ceiling.
Simplify around coherent responsibilities and product value while retaining the engineering work needed to meet the acceptance gates.

## 16. Explicit exclusions and future extension boundaries

| Deferred | V1 foundation that must survive |
| --- | --- |
| Multiple Hosts within one System | Logical Host identity, transport-independent typed contracts and resource ownership |
| Nested Systems and communication between independent Systems | Independent System identity, Controller contracts, execution boundaries and explicit connectivity |
| Reusable wiring/software composition templates | Composite mechanical definitions with stable child occurrence paths |
| Integrated AI and paid managed AI service; MCP | Shared engineering operations, discoverable CLI and transaction/authority boundaries |
| Production Units, Fleet, operator roles and release channels | Host identity, System identity, self-describing contracts, secure management and portable immutable releases |
| Host package installation and remote shell | Separate authenticated management authority |
| Individual Library dependency versions, on-demand element distribution, user publishing | Stable immutable versioned definitions and exact independent resolver contexts |
| Persistent recordings, replay, result history and version-to-version comparison | Typed observation provenance, timestamps, current explicit reports and retained release inputs |
| Automatic Component calibration/learning, realtime sim-to-real comparison | Configurable capability models, independent physical measurements and controlled evaluation |
| CFD, thermal and detailed electrical physics, multiple independent supplies | Capability/model boundary, typed physical world and energy ownership |
| Full geometric constraint solver, advanced CAD surfaces and associative references across definitions | Solid-local feature history, stable topology references and in-context design |
| ESP32 execution Hosts, broad target matrices, cloud/distributed build and experiment orchestration | Target profile boundary, Cargo packages and finite reproducible Scenarios |

These are exclusions, not instructions to build speculative extension interfaces.
Future functionality can require internal redesign or migration.
Preserve the conceptual ownership and existing robot authoring semantics where practicable.
Do not promise zero implementation changes.

## 17. Repository reconciliation and evidence ledger

Use the current repository and implementation plan to check the code and qualification evidence for each requirement.
See the [SDK architecture](https://github.com/phoxal/phoxal/blob/9f125b6c6fd7ba49821baccafe62629dd2e2d9f2/docs/ARCHITECTURE.md) for the portable contracts and the [Studio source guide](SOURCE_AND_BINDINGS.md) for authored schema and bindings.

The implementation plan inspected on 2026-11-30 reported work in place: OCCT feature and STEP exchange fixtures, in-context adapter reuse experiments, rigid-body consolidation and effective inertia work, shared CLI IPC and edit batches, independent viewport capture, local Library snapshots, typed observations and removal of persistent recording/playback and Rerun.
It also reported a native Host deadline failure on repeated fan-out runs.
Match each claim to current code, consumers, tests and reproducible fixtures before treating it as current.

The supplied Host qualification report for remote `main` commit `261e8adf` states both boards ran off-device-built light-strip applications with matching 159 callbacks and simulated output results.
Libusb-linked fixtures ran on both physical boards and Jetson CUDA driver initialization detected a GPU.
This qualifies the tested startup, linking and simulated application behavior, not GPIO, camera, motor, generated hardware deployment or GPU inference.
Production Studio-managed Pi support, actual hardware transfer/activation/stop, peripherals and accelerator workloads remain open.
Previous CAD and VM experiments support direction.
Preserve their source/measurements, qualify the current integration and disclose evidence gaps.
These reports were supplied by the user/agent, not independently reproduced in this consolidation.

## 18. Implementation and qualification audit

Use this baseline to compare current repository code, including work in progress, against the approved requirements.
The [implementation plan](IMPLEMENTATION.md) holds the requirement-level audit, with concrete code and evidence, current status, dependency and owner, migration decision and smallest useful acceptance slice.
Preserve code that meets the contract.
Remove obsolete ownership and paths once their replacements have been exercised.
Verify complete engineering workflows.
Update documentation with each cutover and keep target architecture, current usage and historical evidence distinct.
Final implementation and qualification remain subject to review.

Implementation choices still open include the exact schema-1 XML records and CLI names, target-image packaging and supported dependency version checks, scheduler and worker isolation, and timeout bounds.
Also resolve numerical model parameters and tolerances, physical enrollment, exact release manifest layout, detailed UI layout, and performance budgets measured on reference workloads.
These are engineering choices to qualify, not invitations to reopen settled ownership or add infrastructure.

The maintainer approved the conceptual consistency review.
This repository copy consolidates those engineering decisions.
