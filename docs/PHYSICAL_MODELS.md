# Virtual physical models

This guide describes selected simulation models and their limits.
The models run in the captured Rapier world shared by Studio and the CLI.
Author physical capabilities on the Component that owns the relevant Solid or Joint.
The containing System provides the placements, attachments, and resource routing described in the [source and runtime ownership rules](DOMAIN_MODEL.md).
Use measured hardware data to qualify real-device behavior separately.
The table records current models and their qualified bounds.

| Model | Target and units | Qualified behavior | Power and limitations |
| --- | --- | --- | --- |
| Rotational Actuation | Local Rotational Joint; torque in N m, angular speed in rad/s | An admitted Driver request produces a bounded angular impulse per logical step; observations distinguish requested and applied effort and mechanical work. | `max_w` includes `idle_w`; reserve idle/sensor/Computing loads before funding activity from actual remaining storage and output capacity. |
| Rotational Encoder | Local Rotational Joint; single-turn position and resolution in rad | Quantization, timestamp and freshness apply to a rotation about the Joint axis. The source position wraps at ±π before measurement. Optional settings add bias, seeded noise, saturation and delay. | Requires an explicit available physical supply, including an ideal `power_w="0"` Encoder; no allocation gives Unpowered with no value. |
| Passive Rotational Brake | Local Rotational Joint; viscous coefficient in N m s/rad, maximum resisting effort in N m | Implicit viscous damping opposes relative motion, bounds average effort and its stopping impulse, and reports dissipated mechanical work. | Needs no Driver, Host or electrical supply; it persists through power loss and provides no stationary holding control or energy regeneration. |
| Linear Actuation | Local Linear Joint; force in N, speed in m/s | Bounded equal-and-opposite impulses at the actual Joint anchors. Effective response includes body mass and off-center angular inertia. | Uses the same captured Driver, supply and idle/activity accounting as Rotational Actuation. |
| Linear Encoder | Local Linear Joint; displacement and resolution in m | Independent displacement sampling with timestamp, quantization, freshness and optional measurement settings. | Requires explicit available physical supply, including zero-watt configurations; no numeric value while unpowered. |
| Passive Linear Brake | Local Linear Joint; viscous coefficient in N s/m, maximum resisting effort in N | Stable implicit damping at the Joint anchors, bounded force and dissipated work. | Independent of Actuation and Encoder; no Driver, Host, electrical supply or stationary holding control. |
| Binary ContactSensor | Local Solid; binary contact, period/freshness in ns, W | Samples whether a solved collision pair is within 1 µm of touching its owning Solid, before callbacks from the preceding completed physics state. | Explicit available physical supply, even at zero W; no peer identity, force, collision-world access, debounce, pressure threshold or swept transient detection. |
| Indicator Light | Local Solid and body-local LED frame/color; binary On/Off, positive W while On | A bounded Driver request funds output only through its exact deadline from the canonical residual activity budget; observations retain mean applied output and joules. | Off at startup, in intervals without a valid request, on retirement or Stop, and on depletion. Optional direct beam with collider occlusion in Scenario probes. |
| Six-axis IMU | Local Solid and body-local sensor frame; angular velocity [rad/s], specific force [m/s²] | Actual sensor-origin point-velocity difference minus gravity, rotated into the sensor frame. Optional measurement settings apply after sampling. | Available physical allocation and declared continuous W. The first specific-force sample uses a completed step. |
| Battery | Integrated Component with an optional local Solid; storage in J, output in W, nominal voltage in V | Ideal finite storage, bounded aggregate output and logical-time debit; exported providers retain one canonical storage identity. | Ideal dock charging uses explicit local interfaces; chemistry and voltage transients are not modeled. |
| Generic virtual Computing | Integrated Component with an optional local Solid and explicit `phoxal.virtual.v1` profile; memory, callback/fuel budgets and W | The Computing capability selected by the System supplies its native Host. | Baseline is 0.25 W once per powered occurrence, including without a Driver; each dispatched invocation additionally consumes 0.1 nJ per reserved fuel unit, funded before execution. |
| Ideal physical dock | A local Solid frame and actual canonical finite Battery; W, m, rad and m/s | Explicit source/receiver roles transfer only when frames qualify at both step boundaries, have opposing +Z normals, matching nominal voltage and a unique physical mate. | Bound by both port rates, source residual output/storage and receiver capacity; one port per Battery, at most 256 ports per Scene; no private API route or Scene wiring. |

## Accepted fidelity targets

Built-in models cover standard capability behavior using authored physical characteristics and model-specific approximation parameters.
A custom simulation Driver can supply specialized endpoints through the same application-facing typed contracts and request physical effects through typed virtual capabilities.
Each public endpoint has one authoritative provider.
Keep physical truth available to the world, Scenarios and authorized diagnostics and deliver sampled capability output to ordinary applications.
Share the selected operating mode with the hardware implementation, and sample on logical time with reproducible seeded variation where a model uses it.
The RGB and depth targets include shared intrinsics and operating mode, bounded timestamped frames and approximate measurement effects such as latency, disparity and invalid depth.
Studio's application camera view should display the sampled frame from the application contract.
Qualify supported physics step sizes independently of each Component's specification-based or measured evidence.

The Vacuum capability models contact eligibility, bounded holding force, an engagement delay, release and grip failure under excessive load.
The built-in model uses a cup-mouth frame on a rigid Solid and a bounded contact radius.
The [Vacuum Tool Fixture](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/components/end-effectors/vacuum-gripper/README.md) uses a 25 mm radius, 30 N holding limit, 20 ms engagement delay and 4 W power draw as illustrative parameters.
The model needs a fresh continuous engagement command and an available simulation supply.
Engagement requires sustained eligible contact with the same dynamic Solid outside the owning System.
The seal uses the center of eligible solved contact points on the cup mouth, including wide faces supported at the rim.
During a grip, the model bounds the applied force and checks cup separation and surface alignment.
The [fixed vacuum load bench](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/fixtures-and-terrain/vacuum-load-bench/README.md) compares a 42.9 N load and a 6.6 N load of the same shape against the illustrative 30 N holding limit.
Representative load, geometry and timing ranges beyond those cases still require quantitative evidence.
Pressure distribution, airflow, leakage and computational fluid dynamics remain future model work behind the same typed contract.

In simulation, the only Battery anywhere under a System automatically supplies all of its powered physical and Computing capabilities.
The power resolver refuses capture if the System contains several Battery occurrences.
An explicitly unmodeled external supply supports simulation for Systems with modeled loads and zero Battery capabilities.
Physical capability and Host limits still bound their consumption.
Battery charge and remaining runtime are unavailable on this supply.
At step 257 of the portable 2 ms Blinker Scene, both the Battery-backed source and a copy using external simulation power had all three indicators on and reported 0.405 W and approximately 0.13687 J consumed.
Battery state of charge, remaining energy and output telemetry belong to the Battery capability.
Physical values identify measured, estimated and unavailable telemetry.
V1 excludes an electrical wiring editor, multiple independent supplies and automatic physical calibration.

## Effort, work and sampling

An optional `servo` on an Actuation admits typed velocity and position requests through the original captured motor resource.
Position control converts coordinate error to a bounded speed request.
The inner velocity controller applies proportional gain and optional bounded integral effort.
It solves the feedback against the speed predicted after the motor's own impulse.
The prediction uses the effective inertia of the actual solver bodies, including any Solids that share those bodies.
The controller retires its target and integral state on expiry, loss of power or reset.
Position targets require authored travel limits within the canonical coordinate range of the Joint.
Velocity and position commands obey the captured effort, speed, power and Motor Response limits.
The Run Inspector reports the target, actual motion, applied effort and the limiting factor.

`motor_response` accepts optional `gear_ratio` and `efficiency`, both defaulting to 1.
Rotational gear ratio is input speed divided by Joint speed.
Joint-side stall effort equals input stall effort multiplied by ratio and efficiency.
Joint-side no-load speed equals input no-load speed divided by ratio.
An optional `rated_speed` and `rated_effort` pair adds an intermediate point to the linear torque–speed envelope.
Mechanical work is charged to the power budget through the configured efficiency.
Optional `stall_loss_w` on `<actuation>` adds electrical loss equal to that value multiplied by `(applied effort / stall effort)²`.
Without a motor response curve, the authored maximum effort is the reference stall effort.
The remaining activity budget is split among active motors in proportion to their configured output above idle.
The same step budget funds both charges and reduces torque when the available electricity cannot cover them.
Joint inertia and passive losses retain their existing ownership.

Motor work integrates absolute effort-times-relative-speed along its admitted impulse using actual effective body mass/inertia and current velocities.
Rotational requests and samples use `Torque` and `Angle`; Linear requests and samples use `Force` and `Displacement`.
Generated bindings and captured resource kinds reject mismatched handles and units before applying effects.
This charges acceleration from rest and powered braking through zero speed.
The non-regenerative estimate includes winding loss where configured.
Motor impulses precede passive Brake impulses for each Joint in captured occurrence-address order.
The existing physics step then resolves constraints, contacts and external physical loads.
The actuator speed limit bounds the speed change from its own impulse.
The constrained motion after the physics step can reflect other motors, contacts, or external loads.
Run data includes the speeds immediately before and after each motor impulse for comparison with the completed-step Joint speed.
Constraint/contact losses do not refund motor energy, and passive Brake dissipation does not debit a Battery.

The passive Brake uses a stable implicit damping estimate with bounded average effort over the logical step.
It cannot reverse relative motion through its own admitted impulse.
Other physical loads can still change the resulting motion.
This is a passive viscous model, not a commanded holding brake.
The current qualification covers effort/passivity at 0.1 ms, 2 ms and 100 ms step boundaries, and controlled 1 ms versus 2 ms motion/dissipation comparisons with 2% tolerance.
These fixtures do not certify arbitrary high-speed or contact-heavy mechanism accuracy.

Sensors sample the last completed physical state before callbacks and effects.
A ContactSensor reports `Measurement<bool>` through its captured portable binding and samples geometric contact on the complete local Solid, including qualified Ground or another independent physical occurrence.
It does not route software messages between those occurrences.
Samples expire at their declared logical deadline, including when that deadline is the completed Step boundary.
Completed-step observations distinguish physical truth, the separately sampled measurement, actual step effects and current powered authority.
An unpowered or expired measurement has no numeric value; zero is a possible valid reading, not an invalidity sentinel.
Depletion invalidates measurements and retires affected powered authority at the completed boundary.
Restored storage alone cannot restart retired Drivers or revive held commands.
Reset or Save & Restart deliberately recreates the Run and its captured initial state.

## Computing energy estimate

The generic virtual Computing profile uses a deliberately conservative workload estimate.
Boot and Tick reserve the periodic callback budget.
Scenario requests through typed Controller ports use the remaining callback and fuel budget.
Each dispatched callback consumes its full fuel reservation at 0.1 nJ per reserved fuel unit.
Successful, rejected and faulting invocations use the same estimate; an invocation refused before dispatch consumes no activity energy.
An idle boundary consumes only the 0.25 W baseline, and a Computing occurrence without a Driver consumes no callback activity energy.
This does not measure retired instructions, native execution time or precise hardware CPU power.
Metadata discovery/build work is preparation, not logical Run energy.

Admission reserves the Board's maximum per-boundary fuel envelope against supply output capacity, once per canonical Computing origin.
Runtime funding reserves every powered physical/Computing idle and sampling load before dispatching callback activity, then funds motor work from the remaining shared energy.
A callback without enough energy for its reserved estimate cannot execute and retires its Host with an observable Computing power-budget diagnostic.
Power loss or inability to fund the required invocation requires deliberate Run recovery; restored charge alone cannot reactivate it.
Read-only step observations report dispatched callbacks, reserved fuel, activity joules and their logical interval separately from Battery storage.

## System consumption estimates

The Test Run inspector and CLI expose the estimated average draw in watts over the last completed simulation interval and cumulative consumed energy in joules for each independent System occurrence.
The estimate uses the canonical budgets for physical loads and Computing, with each consumer counted once through nested or reused definitions.
It applies to Systems with a modeled Battery supply or an unmodeled external simulation supply.
Dock transfers are tracked separately from consumption.
Battery inspection separately reports charge, net draw and any operating time estimate from that supply.
A System estimate becomes available after a valid completed step.
Reset starts a new Run generation and clears the accumulated total.
A new capture also starts fresh totals.
Actuator, sensing and Computing contributions remain model estimates and require quantitative qualification against the applicable evidence.

## Ideal physical dock

A `charge_port` belongs to an integrated Component, targets an eligible local Solid and resolves to one actual canonical Battery.
The port uses the resolved System Battery by default.
It may name a local Battery with `battery`, or explicitly select `storage="integrated"` and assign its typed charging-storage requirement through the owning System.
A Battery publishes a `charging_storage` provider at `cell.storage`; public aliases forward the actual originating Battery through immediate boundaries.
This supports a Chassis port supplied by a separate nested Electronics Battery while preserving source ownership and canonical storage.
The built-in dock model owns energy transfer.
Drivers observe storage through their System’s read-only BatteryMonitor.
A source and receiver on different physical bodies must be within the smaller authored reach, face one another and approach the front of both frames.
Their relative point speed must be within the smaller approach limit, and their nominal Battery voltages must match.
Both captured endpoints of the logical step must qualify.
This is a fixed-step ideal region/interface model, not swept electrical contact, a cable or a precision connector model.
Rotation about the mating normals is unconstrained; no latch, chemistry, conversion loss or voltage transient is modeled.
Qualified reach is 1e-9 to 1 m, alignment is 0 to pi/2 rad, and approach speed is 0 to 1 m/s.
An unmodeled object or unmatched port supplies no energy.
Multiple eligible mates cause an observable ambiguity with zero transfer; no hidden connection is chosen.

The existing worker first integrates physics, debits powered loads and retires depleted authority.
It then transfers energy through qualified ports at that completed boundary.
Transferred joules are bounded by both port rates, source storage and its remaining output budget after all powered loads, and free receiver storage.
The model never creates a Battery or an allocation alias.
Authoritative storage remains in the existing canonical Battery state.
Rounding toward retained storage prevents a tiny unrepresentable debit from creating receiver energy; any representational loss is bounded by floating-point resolution and the readout distinguishes drawn from received joules.
Charge received at a boundary cannot supply another transfer at that same boundary.
One port per canonical Battery is enforced after integration, including forwarded aliases.
This keeps the qualified model outside general circuit/resource graph behavior.

Charging can restore storage and later physical measurements, but cannot undo a depletion retirement or reactivate stale Driver/Host commands.
Deliberate Run recovery must still satisfy admission; Reset recreates captured initial storage rather than preserving live charge.
An initially empty Driver-free receiver can charge without Rust or a Host.
Current active Driver preparation still requires its configured physical and Computing supplies to be initially available.
Source editing/removal uses the ordinary document transaction; deleting a referenced Battery or Solid is refused with the dock relationship named.

## Model limits

Unknown Board Profiles are rejected even when they are unused by a Driver; Studio never silently substitutes the generic virtual profile.
Commanded holding Brake control is unsupported; the qualified Brake catalog is passive viscosity only.
An explicit `mode="holding"` is rejected with that distinction rather than approximated by damping.
There is no implicit physical wiring between independent Scene occurrences.
Their future physical interactions must use a qualified explicit model, not Scene resource assignments or private robot API routes.

Driver bindings remain derived from the owning System configuration through the [portable binding interface](SOURCE_AND_BINDINGS.md).
Passive Brake behavior has no Driver command handle and introduces no additional clock, resource registry or event transport.

Contact samples remain Unavailable until a completed physics collision solve exists; startup does not fabricate a clear contact reading.

## Contact force

Joint collision exclusions apply to the two authored Solid endpoints.
When a Solid shares a rigid solver body with another Solid, its Joint does not exclude that neighbor's contacts with the other endpoint.
Dynamic compound bodies bring their connected solver island to at least eight iterations per step.
Physical Runs bound relative-pose drift before refreshing cached contact geometry to 0.1 mm.

A contact sensor with `range_n` generates a distinct `ContactForceSensor` binding.
The signed reading uses the projected sum of solver normal impulses acting on the Solid, divided by the step duration.
With `against` set, both the binary reading and the force sum use only the named local Solid pair.
Pairing enables collisions between those two Solids under `self_collision="off"` and honors explicit Joint collision exclusions.
Both Solids need separate collision bodies in the solver.
The Solid-local unit `axis` defaults to +Z.
The reading clamps at the signed bounds of its range and uses the same cadence, freshness and supply checks as binary contact.
The measured body stays awake so samples continue at rest.
A Scenario body observation separately reports the sum of normal force magnitudes for an awake body.

## Perception

A `range_sensor` casts from its body-local mounting frame along +Z.
One ray generates a `DistanceSensor` binding.
A planar sector or full circle with up to 32 rays generates `Lidar`.
Ray angles increase around local +Y from −half the field of view, and a full scan omits the duplicated final direction.
The mounting Solid is excluded and a miss produces a fresh reading with no return.
An optional range model adds seeded uniform variation bounded by the larger of `error_m` and `error_ratio × distance`, then quantizes by `resolution_m` and clips to the admitted range.
The same captured seed, Component occurrence, acquisition index and ray index reproduce the same output.

A `camera` specifies its image dimensions, focal lengths, principal point, clipping and cadence.
Both execution modes use the committed physics boundary.
Depth represents optical-axis distance in millimeters, with zero for a miss.
Optional `stereo` parameters specify baseline in meters, native focal length in pixels and disparity step in pixels.
When present, depth is quantized in native disparity space before encoding it in millimeters.
Depth and RGB query the same captured visual surfaces.
The optical index uses GLB bounds and visible triangles independently of collision proxies.
Native primitives use their exact analytic surface.
An alpha-masked opening can reveal the next Solid to both streams.
RGB samples base color, vertex color, base-color textures and emissive materials.
Blend materials use a visibility test, and lighting uses diffuse world light and up to four captured powered emitters with shadows traced against the same visible geometry and alpha rules as the camera image.
Optical distortion, exposure timing, stereo correspondence and measured calibration remain outside the model.
Optional `delay_ns` keeps acquisition and delivery separate for either capability.
A delivery delay must be shorter than freshness, aligned to the physics step and fewer than 32 sample periods.

See the [perception calibration bench](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/perception/range-sensing/README.md) and [camera near-limit Scene](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/perception/camera-inspection/README.md).

## Spring-return switch

The housing and plunger are separate Solids joined by a Linear Joint with a passive spring and authored travel limits.
A paired binary Contact sensor samples when the plunger meets its contact surface.
The spring returns the plunger when the external force ends, including when simulated electrical power is unavailable.
The contact reading follows the ordinary sensor sampling, supply and freshness rules.

Use **Grab** in free simulation or a timed Solid force in a Scenario to move the plunger.
The [Button Indicator](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/getting-started/button-indicator/README.md) publishes the reading through the typed Button port.

## Six-axis IMU

The selected IMU belongs to one local Solid and an explicit body-local position/orientation frame.
Its only quantities are three-axis angular velocity in rad/s and three-axis specific force in m/s², expressed in the current authored sensor frame.
Angular velocity comes from the preceding completed physical state.
Specific force is the finite difference of the actual sensor-origin point velocity across consecutive completed logical boundaries, minus the captured environment gravity, then rotated into the current sensor frame.
The point-velocity difference includes the effect of an offset frame on a rotating body.
The estimate is a fixed-step boundary average, not an exact high-frequency impact waveform.
A stationary supported sensor reads opposite gravity; ideal free fall reads approximately zero specific force.
Startup is Unavailable until a completed interval exists for the complete six-axis sample.
Sampling follows a positive declared period that is a multiple of the Scene step, with explicit freshness and constant W demand through the owning System's physical allocation.
Missing power, completed-boundary depletion and expiry remove the complete sample while preserving diagnostic time.
Restoration can supply a later fresh physical sample without reviving retired Driver authority.
The portable handle returns only this typed sampled value, time and validity, through the existing copied-message Host contract.
The modeled measurement can apply per-axis bias, uniform noise and saturation, and retain each sample until its configured delivery time.
Each Run uses its effective case seed and keeps expiry relative to acquisition.
There is no additional sampling clock, transport or simulation owner.

## Indicator Light output

The selected Light is an indicator/LED output attached to an explicit local Solid/frame and authored color, not a LightSensor.
A bounded ordinary Driver request selects On or Off; it is distinct from a robot public API command and cannot fabricate illumination measurements.
Startup, Host or Driver retirement, and power loss are Off.
Each new simulation interval requires an unexpired request to emit light.
At a deadline that exactly ends a lit interval, the viewport, camera, trace and Scenario probe still report that completed interval's output.
The request is inactive at that boundary until it is renewed, and the next interval is dark if no new request arrives.
Restored power alone cannot reactivate an old request.
Off consumes no indicator activity energy.
On uses its declared W demand until the earlier of the request's exact deadline or the end of the current interval, funded from the canonical budget after fixed loads and Computing activity.
Short requests and partial funding are reported as the mean output fraction over the interval and the actual joules used.
The output is Off when the observation boundary follows the deadline or when power has been depleted.
Joint activity is funded first; indicators consume residual energy in captured occurrence/source order.
The existing source allocation reserves each declared maximum On demand, while actual debit uses only funded activity.
A positive On demand must have a representable positive interval energy at the captured step.
A Light without beam parameters uses a viewport marker in the authored local XY plane.
A Light with a beam emits along its local +Z axis while its current output is On.
Peak intensity is in candela, with squared cosine interpolation to give half intensity at the authored angle.
Direct illuminance uses inverse-square distance with a 1 cm near-field clamp, cosine incidence and a smooth cutoff at the authored range.
A Scenario probe casts a ray against the captured solid colliders, ignoring the emitter, receiver and sensor colliders.
The viewport renders shadow maps from visual geometry.
The probe reports the contribution of the requested LED before exposure or color conversion.
Directional world light and ambient fill affect the viewport, and camera exposure affects only the image.
There is no wavelength-resolved transport, reflected light, lens refraction or Driver LightSensor interface.
Inspection distinguishes the admitted requested state, applied output and energy over its logical interval, and current availability.

## Physical materials

Select a physical material in a Solid's **Physics** panel or under **Environment → Ground**.
Definitions belong to the System or Scene that declares them.
Selecting a Library preset copies its values to the current definition.
Edit a shared material to update all its local assignments, or duplicate it to create a variant.
Default uses generic values of 1000 kg/m³ density, 0.7 friction and zero restitution.
Named materials retain source provenance with the captured Run.
Density determines mass properties for derived Solids, while Manual uses the authored mass, center and inertia.
Physical materials have their own settings alongside visual appearance.

Both surfaces contribute automatically.
The solver uses the geometric mean for friction and the larger coefficient for restitution.
Built-in Ground is a horizontal plane at Z = 0.
Its collision plane gives an ideal cylindrical tread radial support and keeps the selected Ground material.
Use an authored Solid for a finite plate or terrain with edges and thickness.

An optional Solid setting `rolling_resistance_m` adds a contact-dependent resisting moment.
The model uses the last solved contact load multiplied by the sum of the two surfaces' authored moment arms.
The tangent-plane impulse dissipates relative rolling motion, with a cap that prevents reversing it.
Airborne bodies retain their original angular motion.
The contact model represents friction with one Coulomb coefficient.
The [traction example](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/motion-and-contact/material-traction/README.md) shows the effect of three illustrative asphalt materials.

## Imported physical material regions

A single closed STEP solid with a uniform material uses Open Cascade volume, center of mass, and inertia with the Solid's density.
The Convex approximation represents collision only.
An ordinary GLB Solid using Convex supplies validated manual mass, center, and inertia.
The optional `collider="compound"` mode keeps one rigid body with one collider per validated closed convex GLB primitive and retains the original visual materials/textures.
Nested `material_region` declarations map unique used GLB material names to one physical material.
Unnamed and unassigned parts use the Solid's selected physical material.
A material name may cover multiple closed source parts, but duplicate/unknown/ambiguous names are refused.

Compound source parts must be closed, consistently wound, convex and free of overlapping interiors after exact coincident-position welding.
Shared boundaries are allowed within the qualified relative-span overlap tolerance of 1e-8; gaps remain empty.
Open material-face sheets, nonconvex or disconnected surfaces within a primitive require external source repair/splitting or deliberate ordinary Convex approximation with manual mass.
The supported bounds are 64 parts, 1024 welded vertices and 2048 triangles per part, 8192 total welded vertices, 16384 total triangles, four million convexity comparisons and eight million overlap vertex projections.
The captured Scene is bounded to 16384 collider parts before allocating its physics world.
A part's maximum span must be 1e-6 to 1e3 m, center offset at most 1e6 m, with stable representable positive volume and inertia.
Unsupported or excessively complex qualifications refuse Compound mode while preserving ordinary visual import.
Qualification is prepared and cancellation-bounded on the existing asset worker.

Derived mass integrates the actual qualified source triangle volumes at assigned densities, including their center/inertia and parallel-axis combination.
A whole-Solid manual mass override remains available and distinct from per-part contact properties.
Uniform scale and source-axis conversion apply once to both geometry and mass; doubling length multiplies mass by eight and inertia by thirty-two.
Each collider uses the existing geometric-mean friction and maximum-restitution policy, while all parts share the same Solid motion, capabilities and execution owner.
This is a rigid regional model, without deformation, material chemistry or a new physical resource graph.

An imported Solid can use `collider="cylinders"` with manual mass properties for axial contact proxies.
Each `collision_cylinder` describes a labeled region using its radius and nonoverlapping axial span along Solid-local +Z.
The cylinders share the Solid's motion and can use different contact materials.
The original GLB supplies the visible surface.
See the [DDSM115](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/components/motion-and-mechanics/ddsm115/README.md).

An imported fixed mesh can use `material_region` to assign contact materials to GLB material names.
Mesh repair preserves the surviving face assignments across welding, and the solver looks up the combined coefficients per contact manifold.
At a boundary, Contact groups can show both material regions of the same collider pair.
Normal impulse is summed within each group.
The representative point locates the group on the surface.
See the [asphalt comparison](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/motion-and-contact/terrain-traverse/README.md).
