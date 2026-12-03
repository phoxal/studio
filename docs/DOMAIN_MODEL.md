# Source and runtime ownership

This guide summarizes source and runtime ownership under the [approved v1 architecture](PHOXAL_V1_ARCHITECTURE.md).
The [implementation plan](IMPLEMENTATION.md) tracks the direct schema 1 migration.
The [source and bindings guide](SOURCE_AND_BINDINGS.md) covers the current implementation during the cutover.

| Owner | Responsibility |
| --- | --- |
| Project | Engineering workspace indexed by `project.xml`, with at most one locally owned System, reusable definitions, Scenes, and exact dependency selection |
| Integrated Component | Local Solids, Joints, physical capabilities and interfaces, internal physical routes, and an optional Driver |
| Composite Component | Occurrences of other Components, persistent mechanical attachments, and an assembly reference frame |
| Driver | Typed API, hardware implementation, and optional custom simulation for an integrated Component |
| System | A purposeful machine's Component composition, rigid attachments, hardware connectivity, Driver settings, typed software connections, optional Behaviors and Controller, and one Host when executable |
| Behavior | Reusable Rust package that declares its own typed ports and settings |
| Controller | Optional public System contract exposed through port mappings or an executable Rust program |
| Scene | Reusable environment, fixed objects, and initial placements of its independent participants |
| Scenario | System-owned experiment with a Scene reference, subject and experimental placements, conditions, assertions, measurements, and optional Rust code |
| Free simulation setup | Initial placements and interactive testing independent of authored Scenarios |
| Run | Immutable captured input, logical time, admitted authority, and independent execution state |
| Development target | Physical Host identity, credentials, and peripheral bindings used for hardware testing |
| System release | Named portable ZIP that preserves frozen Project inputs, selected immutable applications, target requirements, and available qualification evidence |

## Projects, definitions, and occurrences

A Project has zero or one owned System.
Every System source inside a Project resolves through that Project's declared root `system.xml`.
A Scene in another Project references that root as external or through an exact Library dependency.
A robotics repository can contain several Projects with distinct engineering lifecycles.
Standalone Components and Behaviors can be authored in a Project without a dummy System.
Project Settings can add the sole System at root `system.xml` without changing the Project's startup definition or other resources.
The target project layout removes the `systems/` directory used for multiple locally owned Systems.
External Systems are independently owned definitions that a Scene can reference by local Project path or pinned published definition.
Local external inputs are captured when a Run starts.
Pinned inputs resolve to exact source revisions.
An external System never becomes a child of another System.
Each Project selects one immutable Git Library snapshot.
Published UIDs resolve inside that snapshot, while each definition retains its own semantic version.
An external System keeps the snapshot selected by its own Project.
The Library publishes Components, Behaviors, Systems and reusable Scenes.
A System owns its Scenarios and Controller.
Project registration indexes Scenario source as part of the System's engineering workspace.
A published System may include its Scenarios in that Project.

A reusable definition has its own UID and version.
An occurrence has a stable identity distinct from the definition and its display name.
A Run gives occurrences fresh runtime instances and generations.
Multiple occurrences of the same Component definition retain independent placement, settings, bindings and runtime state.
An editable Library copy receives a new UID and records its original definition's UID and version.
Read-only Library use resolves the same definition identity until the engineer explicitly updates the Project's snapshot.
A System's bill of materials expands composites and counts integrated Components by occurrence.
The [implementation plan](IMPLEMENTATION.md#remaining-implementation-and-qualification) tracks dependency and release work.

## Mechanical composition

Integrated Components own Solids, their movable Joints, and physical capabilities such as Computing, Batteries, sensors and lights.
An integrated Component can own one Driver workspace beside its `component.xml`.
A passive bracket can be an integrated Component with one Solid and no capabilities, interfaces, or Driver.
An integrated purchased arm can own multiple Joints and expose a vendor motion API through its Driver.
Its hardware implementation uses the vendor API, and its simulated implementation uses the same public contract.
Internal capabilities are available to its implementation and become public software ports only through an authored contract.

A composite Component owns a mechanical assembly of constituent Components, including nested composites.
Reject cycles when resolving definitions.
A composite owns no Driver, application Behavior, Controller, or Host.
A homemade arm can combine printed parts and standard actuators as one reusable definition.
Its constituent actuator occurrences remain addressable by the containing System for hardware wiring, Driver settings, and typed port connections.
All required Drivers of an executable System run on its one Host.
Reusable wiring and software templates for composite Components remain later work.

Systems own mechanical relationships between their Component occurrences.
A System selects its primary body and Computing Host from its Component occurrences.
A Joint connects Solids within their integrated Component, and a rigid attachment connects resolved Solid endpoints within the containing assembly.
The target of a rigid attachment can be a moving Solid, such as a motor shaft that carries a wheel.
A saved attachment retains the endpoints and their relative frame.
A named Mount identifies a frame on a Solid, and a composite can explicitly expose a direct child's Mount for use in its containing assembly.
Placement evidence can suggest an attachment during an explicit placement operation.
Ambiguous or missing evidence needs a user choice.
Gap and interference inspection remains advisory for a valid attachment.
A capture uses the saved endpoint identities, frames and geometry.

In-context authoring creates a local reusable Component definition while supplying surrounding geometry as temporary modeling references.
A mounting bracket can use temporary references for two motor placements and retain its own parametric dimensions when the references are gone.
The containing assembly owns the bracket's physical attachments.
One source definition can be inserted twice with different placements.

## Software, hardware, and simulation

A passive System can participate in a Scene's physics without software or a Host.
During authoring an incomplete System may also lack a Host.
Capture of a System with executable software requires exactly one logical Host.
Driver, Behavior and executable Controller instances use that Host without per-program placement or inheritance settings.
The System selects a Computing capability on an integrated Component using its stable occurrence path.
The containing System owns the physical wiring and admission determines that the Host can satisfy its Drivers' peripheral requirements.

A Behavior can control a Component directly.
A declarative Controller can publish existing ports, while an executable Controller uses the Behavior execution model.
Each program declares its typed port and configuration contracts.
Application communication uses Command, State and Event with explicit authority, freshness and lifecycle semantics.
Multiple independent Systems may share a Scene and interact through physics.
Each executable System retains its own logical Host and runtime state.
Inter-System application networking remains outside the v1 scene contract.

Ground truth, sampled capability outputs and applied effects are separate concepts.
Solids own geometry and mass properties, Joints own mechanical axes and travel limits, and physical capabilities own hardware ratings and operating modes.
Simulation models own approximation parameters such as latency, noise and response curves.
Driver settings own communication details, and Component occurrences own installation placement.
Use one authored operating mode for the simulated and physical implementations where their common contract supports it.
The application receives measurements only through typed capability outputs.
Scenarios and authorized diagnostics can inspect ideal physical truth separately.
Prefer configurable built-in models for ordinary Components and use the optional simulation Driver when a specialized contract needs custom implementation.
An integrated Component can mix built-in and custom providers and assigns exactly one authoritative provider to each public endpoint.
Custom simulation requests effects and samples observations through typed virtual capabilities.
Required physical ports need a hardware implementation for Hardware Test.
The physical world owns motion, loads and contacts.
Validate physics integration against controlled physical cases independently of hardware measurements used to calibrate an individual model.
A standard Vacuum gripper exposes engagement, release and grip status through a stable contract as the underlying suction model evolves. [Current physical model limits](PHYSICAL_MODELS.md)

## Power and telemetry

Battery is an ordinary integrated Component capability with its own capacity, discharge model, power limits and telemetered state.
The Component owns the geometry and mass, and its optional Driver can read available hardware telemetry from a BMS.
Each System uses the only Battery in its Component occurrence tree as its modeled supply for physical and Computing loads.
Several Battery occurrences make the supply ambiguous and prevent simulation capture.
Component-local power declarations apply only to standalone Component capture.
An explicitly unmodeled external supply allows simulation with modeled consumption and unavailable battery charge and remaining runtime.
Motors, sensors and Computing own their own consumption estimates.
The System derives totals such as power, energy use and estimated operating time from the applicable capability measurements and avoids double-counting nested Component occurrences.
Battery statistics remain on the Battery capability.
Hardware statistics identify measured, estimated and unavailable values.
Electrical wiring and multiple independent power domains remain future work.

## Free simulation, Scenarios, and hardware tests

A Scene owns the environment and the placements of its own independent participants.
A reusable Library Scene can include explicitly referenced external Systems and remains independent of the importing Project's System.
A Scenario places its owning System in the selected Scene and owns its experimental placement overrides, conditions and assertions.
Free simulation has its own initial placement and interaction setup.
Each Run captures the resulting world and execution inputs without changing the authored Scene or Scenario.
A Scenario produces the current result with assertions, metrics, execution diagnostics and candidate identity.
A Scenario may manipulate passive runtime occurrences through typed handles and use exposed Controller ports for intentional black-box tests.
Executable System participants must be placed before execution.
A passive spawn or clone receives fresh runtime identity, and removal retires its handle.
Reset restores initial placements and invalidates handles and authority from the previous generation.
Restart captures current source, and a preparation failure preserves the earlier capture.
Pause preserves inspection context and Step advances the configured logical interval.
Recent live measurements stay bounded and in memory.
Camera frames and current reports can be explicitly exported.

Physical testing runs the current immutable captured candidate on an authenticated development Host.
Target identity, resource checks, explicit actuation authority, command expiry, deliberate start and stop, and failure handling are part of the engineering workflow.
A physical emergency stop remains an independent hardware boundary.
Autonomous testing can continue under the admitted lifecycle without a continuously connected Studio session.
A named System release packages the frozen Project and its resolved dependencies, required assets, selected simulation and physical artifacts, locks, build provenance, and available evidence.
It reuses the captured artifacts and excludes credentials, VM images, caches and machine-specific peripheral bindings.
Build identity stays in artifact metadata, and the named release carries the published version.
Complete physical artifact packaging, authenticated Host operations and native target qualification remain implementation work.
