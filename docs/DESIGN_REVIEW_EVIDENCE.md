# Studio design review evidence

This guide records the qualified workflows and representative full-window captures.
The detailed internal review captures remain with the development record.

## December 3, 2026

### Managed Free Play and catalog qualification

In Studio, the Controlled Rover Scene started through **Play**, paused, accepted a step and stopped while retaining its capture.
The first full-window review showed preparation in both the application header and the viewport card, alongside the transport state.
The compact review keeps the detailed progress and **Cancel preparation** next to the model.
The application header carries preparation status when the simulation is outside the visible workspace.

The powered catalog fixtures use the same managed applications as Studio's Free Play path.
The Rover traction fixture writes each surface material to the Scenario's linked environment Scene and checks the resulting wheel contact and motion.
The paired gearmotor fixture shares the catalog motor and spin Behavior while each bench resolves its own Computing capability and supply.
The managed worker cases cover resetting captured camera applications and stopping one or more blocked Hosts.
The Scenario compiler and executable launcher have a single managed path for Studio, the CLI and qualification.

| Full-window capture | What to check |
| --- | --- |
| Compact Free Play preparation | The Rover, authored Structure, preparation stage and cancel action fit together. |
| Compact Free Play running | The managed capture replaces the authored tree with runtime occurrences and keeps transport reachable. |

### Managed Scenario runner and test configuration

Studio's Scenario task uses managed Linux for viewport, background and repeat runs.
The offscreen tests exercise those same entry points with authored fixtures.
The tests for layout, source editing and passive viewport inspection still run with no prepared guest.

In the first full-window recovery review, the configuration repeated the locked Test ID and clipped the deadline guidance.
The final configuration identifies the test once and shows the complete manifest and deadline fields above the footer at the minimum window size.
Closing configuration returns to the same test.
Restoring the manifest refits the existing runner so the seed input and both run actions can be used immediately.
Closing the Results drawer preserves the viewport camera, including a view that the engineer has moved off center.
Narrowing the drawing area or opening an anchored panel still recovers framing when it would cover a previously visible model.

| Full-window capture | What to check |
| --- | --- |
| Compact test configuration | The manifest, simulation deadline and footer are fully visible together. |
| Compact runner after recovery | First-use download size, seed input, source controls and both run actions fit in the recovered dialog. |
| Results expanded and collapsed | The top view keeps its off-center framing as the viewport gets taller. |

### Powered Scenario qualification

The first full-window Rover review showed the model throughout preparation, but the two headers repeated **Scenario test** and left out the authored participants.
During preparation, the task header now identifies the Scene and System under test while the viewport card reports progress and offers cancellation.
The run shows its capture status once the snapshot is ready, and the application header reports the execution state of the simulation in view.
The first completed run left part of the Rover outside the viewport.
Studio now reframes clipped geometry on completion if the camera is still in its automatic position.
Camera adjustments and active robot following keep their view.

The managed cases exercise Rover Controller ports with independent Free Play, repeatable physical interventions, unanswered commands, bounded Driver diagnostics and motor effort, work and electrical power.
The typed Light panel tests cover three emitter types, Controller admission and command delivery at a simulation boundary.

| Full-window capture | What to check |
| --- | --- |
| Rover preparation | The Scene role, System under test and startup progress appear above the visible model. |
| Rover result | The same viewport remains inspectable with the completed seed and three passing checks. |

### Scenario manifest preflight and managed qualification

With `tests/settle/Cargo.toml` removed from a disposable Scenario Basics Project, the old Studio runner advertised a 617 MB download.
The CLI reported an unavailable managed environment before it reached the missing manifest.
The CLI now reports the saved manifest path and exits without creating the build environment.

The first native fix put the recovery text in a popup over the seed field.
The final compact dialog gives the manifest path inline and keeps **Configure test…** in the footer.
The smaller dialog keeps the warning and recovery action visible together and leaves the Scenario workspace in view.
**Configure test…** opens the selected Scenario's Cargo manifest field.
Restoring `Cargo.toml` returned the same runner to **Ready to test**, and **Run in Viewport** passed all three checks with the prepared environment.

The focused Scenario cases now use the managed builder and runtime for a host-free runner, free simulation independence, outcome and deadline checks, sweeps, batch reuse and compiler recovery.
The host-free runner case retained a Linux executable and proved that its build could see only loopback networking and could not read a workstation canary outside its source capture.

| Full-window capture | What to check |
| --- | --- |
| Missing manifest at minimum width | The warning contains the exact path and the recovery action stays above the bottom edge. |
| Restored test passed | The viewport remains visible with the three passing checks summarized below it. |

### Authored Host target and build readiness

The System Host Inspector displays the authored operating system, CPU architecture and platform, with the exact Rust target under **Build details**.
**Open Host Component…** selects the Computing capability that owns the target.
The first Component capture showed simulation capacity above the new controls and pushed the physical target below the fold.
The final editor opens with the physical target in view and puts virtual memory, power and Driver reservations under **Simulation model**.

In a disposable Button Indicator Project, selecting **Raspberry Pi OS Trixie** produced an ARM32 draft and derived `armv7-unknown-linux-gnueabihf`.
Apply and Save updated only the Component, keeping the Host label, mounting and System assignment.
After reopening, a **Simulation only** draft could be canceled with the saved Pi target intact.
`host requirements` selected `raspberry_pi_2b` for that saved Project and `jetson_orin_nano` for the Jetson copy.

The Jetson Inspector showed 520 of 617 MB during its first compilation check, and cancellation returned it to the first-use state without publishing an installation.
With the build environment installed, a Jetson check completed with **Application constructor checked**.
The compact Dark Pi Inspector displayed the 1.87 GB first-use size and the correct target under **Build details**.
These are local authoring and compilation checks.

| Full-window capture | What to check |
| --- | --- |
| Component platform editor | The physical target is visible at the top, with simulator capacity under its own heading. |
| Pi System Inspector, compact Dark | The operating system, ARM32 architecture, platform and download size fit the panel. |
| Jetson compilation download | Live progress and cancellation appear beside the target being checked. |
| Jetson compilation result | Local build readiness and the completed constructor check have separate labels. |

### First-use connection checks

In a disposable Button Indicator Project, the old **Find Compatible Inputs** flow stopped at a missing-builder message that sent the user to the terminal.
From a fresh profile on Apple silicon, the same action prepared the environment from the Inspector and verified `indicator.button.pressed` as a compatible input.
A separate fresh profile completed **Review Selected Input** and reported that both ports use the same Rust payload type.
The saved Project files matched the starting copy after both checks.

The first compact capture showed that a long download label wrapped awkwardly and the alternate action competed with the active check.
The final Inspector shows the size before starting, keeps the transfer numbers together, and distinguishes **Cancel check** or **Cancel review** from **Close Draft**.
Canceling either check preserved both endpoint fields.
The final compact capture shows a transfer at 429 of 617 MB.

| Full-window capture | What to check |
| --- | --- |
| First-use notice | The download size appears before the two check actions. |
| Download and cancellation | The transfer fits on one line and the controls distinguish stopping the check from closing the draft. |
| Reviewed input | The result explains why Apply is available and the selected route remains highlighted. |

### First-use software validation

On Apple silicon, `system ports` started with an empty state directory, downloaded the 617 MB managed build environment, and returned four saved Button Indicator ports as JSON.
The saved System, Component, Behavior, Scenario, and Driver workspace checks passed with the prepared environment.
`host requirements` selected Jetson Orin Nano and `host verify` accepted a matching package report fixture.
The saved Project files were identical before and after the checks.

The first native review showed that the download message pushed Build across the compact toolbar.
The shorter label keeps the transferred and total sizes beside **Cancel validation**, with full wording available on hover.
In the final compact review, **Validate** showed 398 of 617 MB transferred and cancellation returned to the regular toolbar without publishing an installation.
With the build environment prepared, **Last validation passed** appeared and the graph drew distinct state and command endpoints.
The Component's **Configure Driver → Check now** also reported **Passed** in the managed build environment.

| Full-window capture | What to check |
| --- | --- |
| Compact download progress | The transfer size, cancellation and Build fit in the command row above the graph. |
| Completed validation | The success status, port directions and Inspector disclosures are visible together. |

### First-use hardware candidate build

With a fresh Apple silicon profile, the previous `build --physical` stopped before Cargo for a saved Jetson-targeted Button Indicator Project.
The same command now prepares its environment and writes `application`, `Cargo.lock`, and `hardware.json`.
The application is a Linux ARM64 executable, and its checksum and lockfile checksum match the manifest.
The subsequent `check --physical` checked the authored hardware Driver and application constructor for Jetson Orin Nano.
An independent physical topology fixture checked the original Hardware packages, selected the authored target, and rejected an unsupported target.

The first native review showed that setup progress needed to sit beside **Cancel Build** without repeating the inactive build instructions.
The compact Dark review captured actual download progress at 465 of 617 MB and verified that cancellation returned to **Build Candidate** without publishing an installation or candidate.
In Light appearance with the environment prepared, **Build Candidate** produced a Jetson Orin Nano candidate while the Host was disconnected.
The completed state tells the user to connect before transferring the candidate.
These are local build and cancellation checks.

| Full-window capture | What to check |
| --- | --- |
| Dark Hardware, compact | The download progress and Cancel Build appear together inside Hardware Candidate. |
| Light Hardware, desktop | The authored target and completed build are visible, with transfer disabled until a Host connects. |

### First-use simulation preparation

In a disposable copy of the Button Indicator Project, **Play** showed a 617 MB first-use notice and started preparation directly in the Scene.
The original flow opened a separate setup dialog.
The first inline progress card covered part of the button model, and the Scenario title clipped while there was room for it.
The final card sits in the upper-right of the clear viewport, and the title uses the room available beside **Return to setup**.
The compact review recorded an actual transfer at 388 of 617 MB and verified that **Cancel preparation** returned to the Scenario with a **Cancelled** result.
The cancelled installation published no environment, and the saved example files matched the repository copy.
In Light appearance, the Scenario runner showed background preparation stages and **View test results** opened the diagnostic from a deliberately broken Rust test program.
The failure body now surfaces the compiler message above the full diagnostic.

The initial cold Play installed both managed images and reached application preparation, where Cargo registry DNS failed.
Dependency acquisition now makes one fresh guest attempt for an observed lookup failure.
If the lookup still fails, Build Output gives a connection and retry message and retains the complete Cargo diagnostic.
With the prepared environment, the CLI Run advanced 40 steps without a Host fault, the Scenario passed all three assertions at seed 7, and Build exported the Virtual Host application and lockfile.
Native free playback reached Running and stopped normally using the prepared environment.
An independent cold CLI regression downloaded the pinned 617 MB image, installed both seeds, and ran the Light Strip Scene for 257 steps with all three outputs on and zero Host faults.
The second CLI Run reused the installation without starting preparation again.

| Full-window capture | What to check |
| --- | --- |
| Dark Scenario, compact | Download progress and cancellation are visible above the viewport while the model and full Scenario name remain readable. |

### Managed environment recovery

A disposable Button Indicator Scene on Apple silicon reproduced the CLI error that asked the engineer to move an incomplete installation by hand.
The native Scene now offers its ordinary build preparation and shows the download size before starting.
The full-window review showed **Starting simulation**, the verification stage and **Cancel preparation** without covering the model or the Structure panel.
Studio downloaded the shared environment, verified and installed the replacement, preserved a marker in the previous directory, and reached **Simulation · Running** with the logical clock advancing.
**Stop** returned the Scene to **Ready to play**, and the isolated app instance was closed.
A second native run canceled during the transfer and returned to **Build setup · 617 MB download** with the earlier installation intact.
Focused checks cover keeping the earlier files, restoring them if installation fails, and rejecting a symbolic link at the destination.

A separate Apple silicon CLI run started with incomplete Raspberry Pi builder and runtime directories and a prepared shared Linux builder.
It verified and installed both replacements and preserved a separate marker from each earlier directory.
The original scratch Project used a retired SDK dependency, so the execution check used the public Light Strip sources from Examples with only the emitter Host's Raspberry Pi settings changed.
The same installation then ran the powered Scene for 262 steps without a Host fault and reused both installations without downloading again.
The Light Panel Scenario also passed all three assertions at seed 7, including the measured on and off commands for all three emitters.
This check used an emulated Raspberry Pi Host.

### Project Settings and Resources

The native review found **Save changes** inside the scrollable form, where the bottom of the control was clipped.
The footer now keeps Save and Discard actions visible, and General puts the editable settings before the folder and startup file.
Resources shows the active definition and gives other definitions an **Open** action with their name, kind, version and relative path on compact rows.
The dedicated creation form puts **Create and Open** and **Cancel** together in its footer.
In Studio on Apple silicon, the setting changed to metres and survived reopening, and **Create and Open** saved Mount Plate and opened it in Component Design with the Project still active.
The review closed the app, and the focused compact-workbench check verifies both footers and that canceling Component creation keeps the saved resources intact.

### Component tool tabs and Sketch contrast

The full-window review of an existing mechanism identified a separate row for the Solid and Mechanics tabs, opaque Solid faces behind the Dark Sketch, and a Dark panel that let a strong axis show through its text area.
Solid and Mechanics now sit beside the Component Design context, giving the viewport about 37 more logical points of height in the desktop fixture.
The final version measures the entire context control so its label is visible when it fits.
Clicking **Mechanics** showed the Joint, Mount and Capability tools, and Left Arrow returned focus and tools to **Solid**.

The orthographic Sketch shows unlinked Solids as translucent context.
The Dark grid is visible through the context, and the Dark panels keep their content readable where an axis crosses behind them.
In both themes, the 70 mm dimension clears the Horizontal marker after reframing at the minimum window size.
Dark review hid and restored the Browser independently and added a temporary circular profile directly on the drawing canvas.
Light review hid and restored the Sketch Palette independently.
The review discarded the temporary circle and closed both Studio instances with matching source checksums.

The Dark Assembly and Scene reviews checked desktop and compact framing with both anchored panels open.
Frame Selection kept the mechanism clear of the panels at both sizes.
The Scene Environment fields have their own scrollbar, and **Done** remained visible in the compact layout.

The offscreen checks cover tab placement and command availability, compact Sketch framing and annotation layout, and restoration of authored shading after Sketch editing.

| Full-window capture | What to check |
| --- | --- |
| Dark Component, desktop | The context and both tool tabs share a row. |
| Light Component, desktop | The selected Housing is framed between the Browser and Inspector. |
| Dark Sketch, compact | The drawing and grid remain legible on translucent model context. |
| Light Sketch, compact | The drawing tools, completion actions and independently collapsible panels fit together. |
| Dark Assembly, compact | The selected occurrence fits between the Assembly Browser and Inspector. |
| Dark Scene, compact | The selected system fits between Structure and Environment with the simulation controls visible below. |

### Managed Cargo graph resolution

A cold native **Build Simulation** reached **Virtual Host · Current** with workstation Cargo disabled.
The full-window review showed that the footer status was too far from the command that started the build.
Develop now shows **Building…** in the toolbar and focuses **Build Output…** when the progress menu opens.
The menu can still cancel the active build if its configured Host changes during preparation.

The CLI built the Button Indicator executable, advanced the saved Scene by 40 steps without a Host fault, and passed all three Scenario assertions at seed 7.
Both **Build** and **Test** produced lockfiles with workstation Cargo replaced by a failing probe.
The probe was never invoked.
An unchanged **Run** issued zero Cargo metadata or compiler commands.

The Driver check probe covered the Component and its Driver workspace entry points.
It confirmed that the compile guest could read its dependency configuration but could not write to the disk, had only a loopback interface, and lacked a harmless workstation file and environment variable.
The managed physical compile-check used the original Driver hardware members for the authored Jetson target and rejected an unsupported target.
The locked check rejected a runtime APT requirement changed during preparation.
The snapshot test covered workspace inheritance, exclusions, and external target paths while keeping Rust source contents and workstation Cargo configuration out of the acquisition snapshot.
With a runtime installed and no builder, the command stopped before invoking workstation Cargo.
A version of the Button Indicator fixture with isolation probes passed the three original assertions and one additional Scenario assertion.
Both execution guests saw only loopback and could access neither the workstation marker file and environment variable nor the compiler's dependency mount.

## December 2, 2026

### Managed Cargo dependency acquisition

A cold **Develop → Build → Build Simulation** on the Button Indicator Project finished with **Virtual Host · Current** on Apple silicon.
The full-window review showed that **Compiling…** appeared during dependency preparation.
The status bar now says **Building…**, and **Build Output** reads **Preparing dependencies and compiling…** while keeping **Cancel Build** available.

The CLI built the ARM64 application, ran 40 steps with zero Host faults, and passed all three Scenario assertions at seed 7.
A Rust source edit rebuilt the application while retaining the same cached dependency disk.
The Driver check probe rejected workstation vendoring, verified that the guest could read its dependency configuration but could not write to the disk, and saw only the loopback interface.
It also confirmed that a workstation file and environment variable were absent in the compile guest.

### Managed execution from Build, Play and Test

The native review used a disposable copy of the Button Indicator Project and a provisioned build and runtime environment.
Develop reported the Host target and offered **Build Simulation** directly.
Build finished with **Virtual Host · Current**, and **Play** entered **Running** from the saved Scene.
The Scenario runner kept the seed, source and launch controls together.
**Run in Background** finished with three passing assertions.
Run options is disabled until there is a capture to inspect or control.
The review aligned the target label in the Build menu and shortened the Scenario dialog while keeping the source actions and footer visible.

The CLI built the ARM64 application, ran 40 simulation steps with zero Host faults, and passed all three Scenario assertions at seed 7.
Both execution override flags were rejected by Build, Run and Test.
With a configured runtime and no builder, Run failed before invoking workstation Cargo.
Managed tests reproduced a real compiler failure, repaired the source and successfully retried.
The managed camera test retained full-resolution RGB, depth and stopped-capture inspection.

| Full-window capture | What to check |
| --- | --- |
| Develop Build menu | The authored Host determines the target and the ready environment offers Build Simulation directly. |
| Scenario runner | Seed input, source actions, and both run actions fit in the compact dialog. |

### Section Analysis

The native review used a manifold Component with four through-bores and a System composed of two connected instances.
**View → Section Analysis** opened one section in the active Design frame.
Dragging the XY handle changed the offset from 0 to 11.575 mm.
Picking the top CAD face and entering −8 mm exposed all four bore openings, and **Flip** showed the opposite side at the same offset.
An XZ cut through the System revealed the bore walls of the supply manifold.
The face picker temporarily restored the full view so only authored surfaces could be picked.
Clicking empty space showed an inline message, and **Cancel** restored the earlier section.
The final toolbar closes the plane menu as soon as a choice is made, gives the face-picking instruction its own row, and keeps **Close** visible at the end of the bar.
The viewport softens the grid while the section is active so the cut surfaces stand out.
The fixture's attachment review status belongs to the saved System.

The Component and System XML hashes stayed identical, and the Component's STL export matched byte for byte before and during the inspection.
Automated checks verified cap winding, holes and separate islands, the absence of an authored cap identity, and identical simulated pose, mass, inertia, and RGB and depth pixels.
Screenshots use a 1024 × 672 Light window including its title bar.

| Full-window capture | What to check |
| --- | --- |
| Component face section | The signed face-relative offset is visible and the amber cap leaves all four bores open. |
| Assembled System section | One vertical plane crosses both occurrences, exposing the left manifold's internal walls. |
| Missed face | Inline feedback keeps the assembly visible and leaves a clear way to cancel the pick. |

### Motor section from the CLI

The saved RS PRO 238-9721 System opens with its motor above the XY origin, so the former 0 mm cut could hide the entire assembly.
Choosing an origin plane now starts through the model's bounds when the geometry lies entirely to one side.
In Studio and the saved CLI render, the motor opened at 13.85 mm and showed the shaft, the housing walls and the front openings.
Studio showed the same cut at desktop and minimum sizes, and **Flip** kept the offset fixed.
Closing Section Analysis restored the complete native view with a clean document.

`viewport render` produced the same cut from the saved model, and `viewport capture` preserved the amber surfaces in an independent view while Studio had the section open.
The report identified the plane, resolved offset, side and saved revision.
An explicit offset below the motor returned an error with no PNG, and the original source checksums matched after the review.

![Minimum-size Studio window with the first XY section through the motor](images/design-review-2026-12-03-cli-section/studio-compact.jpg)

![Saved CLI cutaway with amber section surfaces](images/design-review-2026-12-03-cli-section/cli-section.png)

#### Motor section from a planar face

In the full Studio window, **Pick Planar Face** showed the uncut motor and a short instruction beside **Cancel**.
Picking the front plate enabled the offset and **Flip** controls.
The signed −18.9 mm offset exposed the shaft and housing cross section, with the offset and units visible beside the model.
**Flip** kept the offset, and the Design document remained clean.

The CLI picked `motor/front` with a Solid-local ray from `[0.011, 0, 0.05]` toward `[0, 0, -1]` and resolved the face normal along positive System X.
The first render left excessive space on the right because the camera framed the original shaft and front plate even after clipping both away.
The repeated render frames the geometry that remains, with amber caps around the shaft and housing walls and their openings still visible.
The flipped render retained the opposite half at the same offset.
A ray against the curved steel can returned guidance to choose a flat face and wrote no PNG.
The System and Component source checksums matched after review, and a fresh STEP export matched the original STEP data section.

![CLI render framed around the remaining motor after cutting from the front plate](images/design-review-2026-12-03-cli-section/cli-planar-face.png)

### Matching Mounts from the CLI

A disposable motor Project used a 2.36 mm bored hub and a 2.30 mm shaft.
The original current-pose attachment recorded the gap between the loose parts without moving them.
`align_and_attach_mounts` brought the named hub Mount to the named shaft Mount and saved a rigid attachment to the shaft Solid.
The saved CLI, live CLI, and native Mount review agreed on the occurrence pose, frames and geometry acknowledgements.
The same grouped request could also create the hub's CAD and both Mounts before aligning it.
Dry-run preserved the saved sources, and one live Undo restored the loose hub.

Exact CAD inspection found a 0.030 mm gap and zero interference at the attachment.
The collision shapes used for simulation overlapped because the hub's convex collider filled the bore.
The native preview now presents the exact CAD result alongside the collision-shape warning, with both visible at the minimum window size.
The saved assembly completed 40 passive steps with eleven authored Solids, two solver bodies and the original shaft Joint.

![Compact Mount Review with the aligned hub, exact CAD gap, and collision-shape warning](images/design-review-2026-12-03-cli-mounts/review-compact.jpg)

![CLI section through the assembled motor shaft and blue hub](images/design-review-2026-12-03-cli-mounts/mounted-section.png)

### Dark-mode Section Analysis on Robot V1

The compact native review used a disposable copy of Phoxal Robot V1 with 19 resolved occurrences and 20 rendered bodies, including imported wheels, boards and housings.
The XY handle moved the section from zero to 40.696 mm, and the XZ comparison used an exact offset of 36 mm.
The original **Flip** control looked the same on both cut sides.
The revised control keeps its frame and shows its selected state visually and through accessibility.
Toggling it kept the offset at 36 mm on both sides.
Picking empty space showed the inline face instruction, and **Cancel** restored the XZ plane and its offset.
Closing Section Analysis restored the complete view and the normal viewport toolbar.

| Full-window capture | What to check |
| --- | --- |
| XZ section at 36 mm | The offset, inactive Flip button and Assembly Browser are all readable at 1024 × 672 including the title bar. |
| Flipped XZ section at 36 mm | Flip stays selected, the offset stays at 36 mm, and amber fill identifies the exposed section faces. |
| Full robot restored | Close restores the viewport toolbar, complete robot and Source valid status. |

On an Apple M5 Pro, temporary instrumentation recorded eight changed-plane projection updates between 0.49 and 1.37 ms, with a median of 0.80 ms.
The timer measured CPU work from invalidating the cached projection to queuing the updated viewport geometry in the optimized development build.
The focused checks covered flipping and restoring the cut, cap winding and open contours, and unchanged physics and camera samples.
The disposable library sources and imported assets matched the checkout after the review, and the Studio instance was closed.

### Imported Solid appearance

The previous Appearance editor accepted an sRGB edit for the imported gearmotor, but the viewport kept the yellow material after Apply.
The new **Imported colors** and **Override color** options distinguish the asset appearance from the exact authored override.
The override preserves imported transparency and previews without the blue selection fill while the Appearance editor is open.
The native review saved `#2DA293` on the GLB housing, reopened the editor to verify the exact value, and restored **Imported colors**.
It also saved `#E69240` on a Solid referencing a STEP plate.
Source validation accepted the overrides, and file hashes verified that the GLB and STEP assets were unchanged.
A simulated RGB capture changed after an authored override while its matching depth capture stayed identical.
The compact Light review kept the color controls and framed geometry visible at 1024 × 672 including the title bar.
**Show Solid colors** restored the authored preview after testing **Color by Component**, and Studio closed after the review.

| Full-window capture | What to check |
| --- | --- |
| GLB housing | The housing uses its authored override and the separate shaft retains its own appearance. |
| STEP plate | The plate displays the authored color while the exact entry stays visible at compact size. |

### Color by Component

The compact Light review used a System with a three-Solid frame and two occurrences of the same imported gearmotor.
**View → Color by Component** assigned one color per occurrence and kept the shaft and housing together visually.
The first review made the motor copies easy to distinguish in the viewport but left their Browser icons identical.
The final Assembly Browser matches the icon colors to the three occurrences.
Clicking the green motor selected **Left gearmotor**, and opening it gave access to its two Solids.
Enabling the mode in that Component view used the same green as the parent assembly.
Switching back to **Shaded with Edges** restored the imported appearance.
The checks cover the authored source, captured Scene materials, alpha coverage, and selection feedback.
The full-window captures use a 1024 × 672 Light window including its title bar, and Studio closed after the review.

| Full-window capture | What to check |
| --- | --- |
| Authored appearance | The two occurrences use the same imported yellow housing and metal and polymer details. |
| Color by Component | The frame and the two gearmotors have three distinct colors, with matching Browser icons. |
| Nested Component view | The active motor keeps its assembly color and the surrounding assembly appears as reference geometry. |

### Managed hardware compilation checks

The previous aggregate **Check compilation** ran a Project Behavior build script on macOS, where it wrote a disposable workstation marker.
The updated `check --physical` compiled the same System for Jetson Linux in the managed builder.
The build script saw Linux, only the loopback interface, and no access to the marker or its workstation environment variable.
With no builder installed, the CLI reported how to set it up before invoking the workstation Cargo probe.
Studio checks the applied System and keeps the previous result if the user cancels.
The initial compact review repeated the outcome in **Check details** and clipped the Rust target.
The revised report shows the outcome once, states the build environment, and makes the full Rust target selectable.
The final macOS review used the complete 1024 × 672 Light window, including the title bar, and Studio closed after the review.
The focused checks cover cancellation, input freshness, package selection, an undeclared compiler input, and the declared APT requirement.

Full-window compact Hardware check

### Managed System validation

The previous CLI System check allowed a copied Behavior's build script to write a harmless workstation marker.
The updated System check and port inventory compiled in the managed builder with no workstation environment marker, no out-of-scope file and only the loopback interface.
Without a builder, both CLI entry points reported how to set it up before invoking workstation Cargo.
On the Blinker Project, **Develop → Software → Validate** reported progress, then exposed both checked Command ports and their `SetLight` payload.
A deliberate Rust error appeared under **Software diagnostics** with the authored file, line, and a copy action.
The compact review moved **Cancel validation** after the progress text, placed each port's details under its address, and removed the prompt to validate again while a check runs.
Restoring the Behavior returned validation to Passed, and Studio closed after the review.

| Full-window capture | What to check |
| --- | --- |
| Checked ports at compact size | The validation result opens the Inspector and both port addresses are readable while the composition graph remains visible at 1024 × 672 including the title bar. |
| Rust compilation error | The status links to the diagnostics, where the error and authored source are available to read and copy. |

### Managed Driver checks

The previous Component check ran a copied Driver's build script with access to a harmless workstation environment marker.
The updated Component and Driver workspace checks compiled in a freshly prepared managed builder.
The build script verified Linux execution, the absence of the workstation marker and an out-of-scope file, and a guest with only the loopback interface.
Both CLI entry points reported how to set up the missing builder before invoking a workstation Cargo probe.
In Studio, **Check now** opened **Check summary** on the saved light-strip Driver.
A deliberate Rust error appeared in the summary, and **Compiler output** retained the authored source and line number.
Restoring the source returned the check to Passed automatically.
The first successful summary repeated the result in its header and body.
The compact retest showed one outcome, the managed environment, and separate access to the compiler warnings and source editor.
Studio closed after the review.

| Full-window capture | What to check |
| --- | --- |
| Driver check passed at compact size | The centered dialog keeps the result, tabs, source action and footer visible at 1024 × 672 including the title bar. |
| Compiler output after a saved code error | The failed check shows the authored file, line, and compiler error alongside the actions to copy the output or open the source. |

### Managed build readiness in Simulation

The Blinking light strip Scene reproduced a runtime-only configuration in a disposable Studio profile.
The old CLI called a harmless workstation Cargo probe while preparing this Scene.
The updated CLI reports the missing managed builder before invoking that probe.
In Studio, Play and **Build unavailable** open the same recovery message with the Scene still visible and the simulation stopped.
The first desktop review showed a raw Host path in the message, and the first compact review showed the popup overlapping the Console.
The final message identifies the missing builder directly, opens above the transport, and leaves the status bar visible at 1024 × 672 including the title bar.
Escape closed the message and returned focus to **Build unavailable**.
With a verified builder and runtime, the same Scene lit all three simulated emitters at 514 ms with zero Host faults.
Studio closed after the review.

Full-window compact capture

### Scene overlays and clear framing

Native review opened the disposable Fixture placement bench with two fixed fixtures and a free payload.
The baseline had a full-height Structure sidebar and a docked Environment editor.
The first overlay capture showed the right fixture partly covered when Environment opened.
The revised framing keeps the previously clear geometry visible, and the Inspector labels Gravity X, Y and Z with their units.
At 1024 × 672 including the title bar, both panels remained reachable, with independent scrolling and Done pinned under the Environment fields.
During a paused run, the same framing issue appeared when the Run data dock narrowed the viewport and moved a fixture behind Structure.
The final build keeps the framed capture clear when Run data opens.
With no object selected, the toolbar shows Frame all once.
Selecting Payload in Structure highlights it and restores Frame selection.
The native review covered Light at desktop and compact widths, including Play, Pause, inspection and Stop, and Studio closed after testing.
The focused checks cover narrow panel collapse and restoration, framing before and after the Run data dock opens, and preservation of the paused simulation tick.

| Full-window capture | What to check |
| --- | --- |
| Environment at desktop size | The three objects stay clear of both panels when Environment opens. |
| Environment at compact size | Both panels scroll, Done remains visible, and Frame selection fits all three objects between the panels. |
| Paused Scene with Run data | The fixtures stay clear of the captured Structure and the diagnostics dock, with one framing action before selecting an object. |

### Release creation progress

The baseline exported the release but repeated **Create Release** in the window title and its header.
The revised dialog names the Project in the header and keeps the worker’s active step above the scrollable content.
The first full-window export capture showed the selected application partly obscured by the disabled form.
The final version shows a readable summary of the release name and selected artifacts, with **Cancel export** as the only action during the write.
Cancelling the native destination picker returned to the form with the name and application selection intact.
The final native export wrote and verified a ZIP with 5,093 entries from a disposable Light strip Project with a large local source inventory.
The archive passed its ZIP integrity check and included the manifest, saved Project, and selected Trusted Local application.
The focused exporter check canceled at final verification and found neither the ZIP nor an intermediate staging file.
Studio closed after the review.

| Full-window capture | What to check |
| --- | --- |
| Writing the ZIP | The current step, release name, selected target and cancellation action fit without scrolling. |
| Verifying release inputs | The stage advances in the same position while the summary stays visible. |
| Release created | The confirmation shows the exact filename and offers Reveal in Finder or Close. |

### Library thumbnail preparation

The baseline Robot V1 card reported **Rendering model…** throughout the delay before the thumbnail appeared.
The updated card distinguishes loading model geometry, rendering the isometric view and finishing the preview.
The first native pass showed Capabilities moving into the loading card.
The corrected card reserves the full thumbnail height while its contents change, with the resource details below the same divider.
A local CAD fixture used a delayed Open Cascade worker to confirm the loading state and then displayed its finished thumbnail.
Choosing the DDSM115 from a second pending enclosure preview produced the motor thumbnail in the selected resource’s card.
Search, the result rows, resource details and the open and close actions stayed available during preparation.
Studio closed after the review.

| Full-window capture | What to check |
| --- | --- |
| Loading a CAD model | The status sits inside the preview card, and Capabilities begins below the card boundary. |
| Switching to a ready model | The selected motor, its image and its authored details agree. |

### Simulation compilation progress

In the native baseline, clicking the nested target chooser closed the Build menu before another target could be selected.
The revised menu shows the managed profile and **Trusted Local** as two persistent choices, with a check beside the selected target.
Switching between those choices leaves the menu open and updates the description and available action below them.
The Develop status bar shows the active build stage with the target name.
Selecting it opens **Build Output**, where the active step, the System and target, and **Cancel Build** stay visible.
The disposable three-emitter light-strip System built a current Apple silicon application at a 2 ms step.
A second build after changing the local fixture’s Rust build script showed the prior artifact as **Outdated** throughout the new attempt.
Cancelling that attempt kept the prior artifact and offered **Retry Build** in the footer.
The copied fixture used a delayed Rust build script to leave time to inspect live compilation and cancel a real build.
The managed target was selected in native Studio, and the managed download stage was exercised in the focused UI check.
Studio closed after the review.

| Full-window capture | What to check |
| --- | --- |
| Target selection | The checkmark identifies Trusted Local, and the account permissions text stays next to the explicit Build Simulation action. |
| First build in progress | The modal is centered over Develop, with the current step grouped near the System identity and the two footer actions separate. |
| Rebuild at the 1024 × 640 content minimum | The active step and the retained build both fit above the footer without scrolling. |
| Canceled build at 1280 × 800 | The canceled attempt, prior artifact freshness and Retry Build have distinct roles. |

### CAD preview and rebuild progress

The full-window Hole baseline showed **Place Hole** and asked for a face while the exact preview was already being generated.
During preparation, the updated viewport labels the stock **Current geometry**, and the task reports the active worker stage in place of the picking instruction.
The picked face, center, diameter and **Cancel** remain visible while the input controls are disabled.
The exact preview replaced the stock with the visible 6 mm through-hole.
**Add Hole** added one Timeline feature, and one Undo removed it.
Editing the enclosure’s `wall` parameter from 2 mm to 3 mm showed **Rebuilding CAD geometry** within CAD Parameters and returned to Design with the new value applied.
Cancelling a separate rebuild preserved the original 2 mm value without adding an Undo entry.
The native review delayed evaluation in a local wrapper around the current Open Cascade worker so both in-progress states could be inspected in the full window.
Studio closed with the disposable source unchanged on disk.
Focused checks cover the changing Solid name and stage in a multi-Solid rebuild, and the real-worker Hole, Shell, edge treatment and pattern previews.

### STEP import preparation

The full-window baseline showed the empty Sketch prompt while the selected STEP file was being prepared.
The updated viewport kept the Component Browser visible and showed the supplier file name, the current topology check and **Cancel import** in the same card pattern used for simulation startup.
The worker advanced to a framed placement preview with its existing two holes visible and the Browser still reporting zero authored Solids.
**Place** added one Solid with a STEP base in the Timeline.
Cancelling a second import during preparation preserved the first Solid and returned the normal Design controls.
One Undo removed the trial placement.
An invalid STEP showed the selected file name and the importer diagnostic, and the review closed Studio with its disposable XML unchanged.
The native review used a delayed launcher around the current Open Cascade worker so the live progress and cancellation controls could be inspected.

### Simulation names and Test context

The full-window Packaging bench baseline showed floating names over the workcell and repeated the same Scene name in the application and Test bars.
The physics-only Three-part bench review started Play and paused with all three bodies visible and no floating names.
Selecting Drive fixture and hovering Locator showed one tag above each corresponding body while Payload stayed unlabelled.
An earlier capture showed Locator twice, so the final review removed the extra cursor label.
**View → Show All Names** exposed all three tags, and selecting Locator through its tag updated Structure and Quick View.
Turning the overlay off restored focused names while preserving the choice and the paused capture.
The final Robot V1 Scenario review showed the Project in the application header, the Scenario and linked Scene in the Test bar, and the subject distinguished by role.
Short dividers separated the test context, and **Read-only** moved beside the source navigation.
The linked Scene name appeared once in the command bar while Structure retained the Environment and participant details.
The Free simulation landing originally repeated the Project name in the header, command bar and setup card.
The final landing kept the name in the header, the **System under test** role in the command bar and the Scene choice in the card.
The temporary setup originally opened with a tiny robot because selecting the subject canceled its deferred fit.
The final setup showed **Default ground** in the Scene menu and framed Robot V1 when its geometry arrived.
The existing **Place on Ground** action cleared the placement warning and revealed the full wheel without changing the source System.
The review stopped the disposable physics run and closed Studio.
The automated checks exercise the names during paused native execution and the Project, Scenario and Scene roles at the 1024 × 640 content minimum.
The broader folder-results check could not click **Run Test…** after a folder run.
The same failure reproduced on the preceding `0619039d` checkout.
The results-drawer check also reproduced a stale fixed-height assertion on that checkout.
It now verifies the existing 240, 217 and 180 point defaults at the three supported review sizes and passed when rerun.

### Route focus and read-only Develop

Native Light review opened the read-only Phoxal Robot V1 System with eight graph nodes, seven internal connections and several public mappings.
At 43% fit, the baseline selected connection competed with the blue dashed public mappings, and both endpoint labels disappeared.
The updated full-window review showed a blue Motion-to-Left DDSM115 route with rings around `left.velocity` and `motor.velocity` and both labels visible at the same zoom.
Other routes stayed visible in lighter tones, and switching to Table kept the selected connection and its Inspector.
Software and Hardware displayed **Read-only** in the command bar.
Hardware showed the authored Jetson Host as text and kept both the physical wires and interface inventory readable without edit columns.
The first Hardware capture still showed a disabled Check compilation button, which the final full-window capture confirmed was removed.
The isolated Studio app closed after testing.
The offscreen checks cover route priority, endpoint labels, disabled cable gestures in read-only inspection, and available controls in both Develop pages.

### Compact Solid toolbar overflow

Native Light review resized the Solid workspace to the 1024 × 640 content minimum.
The baseline had all eleven tiles in one ungrouped row at this width and relied on wrapping if the toolbar received less space.
The updated Mounting plate review showed separate creation, sweep and finishing groups on one row, followed by More tools.
The panel layout covered the corner of the plate immediately after resizing, so the review used Frame Selection to bring the whole plate and pilot hole between the Browser and Inspector.
The full-window menu capture showed Pattern and Mirror under Repetition, with both rows visible inside the window and Pattern focused.
Enter opened the usual Pattern Task Panel, and Cancel returned to the grouped toolbar.
Widening the window restored both individual tiles while preserving the Solid selection.
The restored Mirror tile opened its usual Task Panel, and switching to Mechanics showed its six commands.
The isolated app closed after testing, and the fixture checksum was unchanged.
The offscreen check exercises one-row geometry, unavailable menu actions, dismissal on widening and the Pattern task entry point.

### Engineering precision in Design fields

Native Light review opened Datum plate in Component Design and expanded Position & Rotation in the Solid Inspector.
The baseline showed a clipped `-0.0000034` mm coordinate, rounded a 45.125 mm dimension to 45.12 mm, and padded the other axes with zeros.
The updated full-window review showed dimensions of 45.125, 30 and 8 mm and positions of 0, 8.257 and 0 mm within the same three-column layout.
Focusing X exposed the full numeric value, and leaving the field returned it to 0 at the selected display precision.
The source stayed valid, the fixture checksum was unchanged, and the isolated Studio app closed after testing.
The numeric field check covers precision changes, metre and radian display, rounding on either side of the zero threshold, and the focus and blur cycle without an edit.

### Reference hover in Align to Plane

Native Light review selected Moving bracket and opened Align to Plane through Transform.
The baseline only reported that the cylinder wall was ineligible after a primary click.
The updated tool showed the flat-face instruction over the wall before selection, then outlined all four visible edges of the Fixture plate face in cyan and named the eligible part.
Clicking the face advanced to the moving step, where the tool identified the exact point on Moving bracket before accepting it.
Preview Alignment showed the movement along the normal while the status still reported unchanged source.
Apply Alignment returned to Design and marked the document as unsaved.
The first full-window capture showed a duplicate Fixture plate label by the cursor and project actions competing with the task.
The final capture showed one eligibility label in the task row, the name-free marker and outline in the viewport, and Cancel Alignment and Frame all parts at the right.
Leaving the face restored the fixed-face instruction, and Cancel Alignment restored Save and Try.
The isolated Studio instance closed with the fixture checksum unchanged.
The native-worker Workbench test covers curved faces, parts in the wrong role, exact reference outlines, and a single source edit after preview that Undo reverses.

### Exact input beside the Sketch drawing point

Native Light review opened the unnamed `layout` Sketch in the disposable Precision review Component.
The baseline showed a blank editing breadcrumb and placed Width and Height in the distant Sketch Palette.
Pressing Tab after the first rectangle point focused the application header.
The updated breadcrumb shows **Editing layout**, and Tab puts focus in the **Width (mm)** field beside the drawing point.
The full-window preview showed 45.125 mm × 30.375 mm above the exact input card, with both anchored panels clear of the drawing.
Tab moved to Height, Enter placed the rectangle, and the Palette reported one closed profile.
With the Palette hidden, the Circle input flipped inward near the lower-right viewport edge.
Zero showed the valid size range and disabled placement, Escape dismissed the fields while keeping the center, and Dimension reopened the blank field for a 12.375 mm circle.
The first full-window capture showed an outdated Tab prompt in the Palette while exact input was already open.
The final Line capture kept **Drawing in progress** in the Palette and showed Length, Angle and the segment preview without that extra prompt.
Enter placed the 40 mm segment at 15° and enabled **Finish Open Path**.
The isolated app closed after testing, and the disposable fixture checksum was unchanged.
The offscreen regression covers exact placement with the Palette hidden, invalid input recovery, Escape and source admission at Finish Sketch.
The focused checks also cover in-canvas placement near viewport edges and exact conversion for construction and arc inputs.

### Reference hover in CAD feature tasks

Native Light review opened the Enclosure stock Solid and entered Fillet.
The baseline clipped the stock on the right and showed a crosshair over both flat interiors and selectable edges.
The final full-window review showed the whole stock within the docked task viewport.
Hovering over a straight base edge showed a cyan outline and an eligibility cue while the Task Panel still displayed **No edges selected**.
Moving into the face interior showed an amber cue directing the user to a straight base edge.
Clicking the edge enabled **Preview Fillet**.
In Shell, hovering outlined the eligible planar face before selection, and clicking it enabled **Preview Shell** with the `+Z` opening listed.
The isolated Studio instance closed after discarding its open draft, with the fixture checksum unchanged.
The offscreen Workbench regression uses the native CAD worker to verify edge and face eligibility in Fillet, Chamfer, Shell and Hole.
It also checks that the task frames clipped stock, moving away clears the outline, and hovering leaves the source unchanged.

### Planar-face hover in Sketch placement

Native Light review opened the plate and cylinder fixture and entered **Sketch → Planar face**.
The baseline showed a blue ring on both the curved wall and the flat plate before selection.
The final build gave the curved wall an amber cue and directed the user to a flat face interior without a click.
Hovering over the imported STEP plate outlined its trimmed face and visible bore rim in blue, with the boundary occluded by the foreground cylinder.
Clicking the highlighted face opened Sketch Editing on a custom plane.
Cancel restored Component Design, and the isolated Studio instance closed with the fixture checksum unchanged.
The native-worker regression verifies a four-edge flat face, immediate removal of a stale outline on pointer movement, rejection of the curved wall, and reuse of the checked face on click.

### Shaded CAD boundaries

Native Light review opened the Electronics enclosure and compared the two View modes in the same viewport.
Shaded with Edges marked the inner and outer wall rims, while Shaded showed the same surfaces alone.
The first capture made the rim boundaries hard to see at Retina scale, so the final build used a slightly wider stroke.
The curved-geometry review showed two bore rims on the imported STEP plate and the cap boundary on the primitive cylinder.
The cylinder wall stayed smooth, and the plate's faces remained clear of triangulation diagonals.
Selecting the plate, enabling Transform objects and framing the selection confirmed that the Transform caption was clear of the anchored Browser and Inspector.
The native worker qualification checked twelve stock edges and the sampled bore rims for both millimetre and inch STEP inputs.
Studio closed after the review, and both disposable source files retained their checksums.

### Sketch geometry status

Native Light review opened Plate and datum, a Sketch with one closed profile, two linked cutouts and one open path.
The full-window review showed both geometry counts above the Palette controls, with the drawing and Finish Sketch in view.
Entering a negative Width showed Invalid Geometry and disabled Finish Sketch while retaining the typed value in the field.
Changing Width to 60 mm put the linked holes across the profile boundary and showed Conflicting Constraints above the scrolling controls.
The review exposed a missing recovery option in that message, which now also suggests resizing the profile.
Restoring Width to 120 mm cleared the warning, brought back both counts and re-enabled Finish Sketch.
Finishing returned to Component Design, and the isolated Studio instance closed with the fixture source unchanged.
The offscreen checks cover these draft transitions and reject overlapping or out-of-bounds cutouts independently of a constraint.

### Constraint-preserving Sketch dragging

Native Light review opened the disposable Rounded bracket Sketch in the Component Browser.
Dragging its arc control point diagonally moved X from 0 to 11.6 mm and kept Y at 60 mm, with a canvas notice explaining that Y follows an expression.
Dragging a corner moved both ends of the horizontal edge together in Y.
Dragging the driven end of the parallel construction guide kept it in place and showed a message directing the user to move its reference.
The full-window review showed both messages clear of the Sketch Palette and Finish Sketch.
The final Palette showed `60 mm` and `tip_height` under Y, while the literal X coordinate retained its scrub handle.
Opening Parameters and enabling Edit dimension expressions revealed the editable Through Y expression for the selected point.
After Finish Sketch and Save, source validation passed and the saved XML retained `through_y="tip_height"`, the horizontal axis and the parallel line relationship.
The focused checks also cover a press and release delivered in one frame, a move that would collapse an edge, and recomputing a driven line from an edited reference path.
The isolated Studio instance closed after each native pass.

### Assembly and Component Design overlays

Native review opened the Structure review assembly, selected Sensor module, and framed that occurrence with the Assembly Browser and Inspector visible.
From the Inspector, Open Component entered the selected definition, where selecting Sensor case opened its Geometry, Appearance and Physics tabs.
The full-window Light review showed the panel edges aligned beneath the viewport tools, with the selected geometry centered between them.
Hiding the Inspector left Sensor case selected in the Component Browser.

The first compact capture showed that the Inspector placed the Solid dimensions below its scroll edge.
Short viewports now give the Inspector a larger share of the canvas height, and the numeric group keeps X, Y and Z together when the fields fit across the available width.
The compact native retest showed all three dimensions and Done in view together, with the framed Solid clear of both panels.
The offscreen layout check covers automatic collapse at 900 points, switching priority, and restoring both panels on widening.
The review app used a disposable preference profile and closed after testing with the fixture files unchanged.

### Sketch framing with limited panel space

At the native 1024 × 640 content size, the 40-point toolbar left all ten tools and Finish Sketch reachable.
With both panels visible, F kept the cutout, outside profile and dimensions between the panels.
After hiding the Browser, F centered the same geometry to the left of the Palette, and the Browser could be restored independently.
The offscreen 840-point layout verified automatic panel collapse, switching priority, framing the profile corners within the remaining space and restoring both panels after widening.
The two native Light captures kept the labels, geometry and active Sketch context legible.
Studio closed with the fixture checksum unchanged.

### Compact Sketch toolbar

The saved Datum layout opened with all ten Sketch tools in one icon row beneath the editing context.
The canvas began 21 logical points higher than in the previous layout, with both panels and the Sketch actions still visible.
Keyboard focus on Circle showed its name and drawing guidance beneath the icon.
Selecting Circle also gave its icon a selected state and showed “Click the circle center” in the Sketch Palette.
At the minimum width the first Display menu covered part of the Sketch Palette heading.
The Display menu is now centered under its icon so its controls fit between the two panels at that width.
The final native check opened Display and Constraints, then closed Studio with the fixture checksum unchanged.
The compact offscreen check verifies the accessible tool names, the single short row and the absence of permanent tool captions.

### Sketch canvas layout prototype

Native review opened the saved Datum layout through the Component Browser in an isolated Studio instance.
The application header showed the work name once, with Component Design, the active Sketch and Finish Sketch in the context row above the labelled tools.
The Component Browser and Sketch Palette shared one aligned heading style and left working space below their content.
Hiding either panel left the other visible, and the canvas kept its width.
At the 1024 × 640 content minimum, framing kept the profile, cutout and construction guide between the panels while Display and Finish Sketch remained reachable.
The first full-window captures exposed misaligned panel titles and a dimension annotation over a Parallel marker.
The panel headers now share the same baseline, and the dimension layout makes room for the line-constraint markers.
The offscreen minimum-size check verifies that clicks on either panel leave the Circle tool waiting for its first point and that the same tool starts on an unobstructed canvas click.
The final native check repeated both kinds of click, cancelled the disposable Circle and closed the app with the source checksum unchanged.
Native review used Light appearance.
The later [Assembly and Component Design review](#assembly-and-component-design-overlays) covers selection inspection in those contexts.
Native Dark appearance and Scene overlays remain open.

### Sketch Display controls

Native review opened a standalone Component and edited an XY Sketch with a rectangular profile, circular cutout, datum path and construction line.
The full-window Computer Use review showed `XY · Grid 0.01 m · Snap on` at the upper left, with the Sketch Palette and Finish Sketch in view.
The fill made the closed region easier to distinguish and left the circular cutout clear.
Review caught a second grid visible after Show Grid was cleared, so Sketch Editing now draws its own guides in place of the model guides.
On the corrected build, switching all five Display controls off left the plane axes and geometry outlines visible and changed the readout to `XY · Grid off · Snap off`.
The checkboxes were restored before closing Studio, and the fixture's source checksum matched its starting value.
The offscreen Sketch check keeps Circle active and verifies that disabling snapping removes the Origin cue before placing geometry.

### Sketch snap targets

| Full-window capture | What to inspect |
| --- | --- |
| Origin | The crosshair sits at the intersection of the sketch axes, with a short label above and to its right. |
| Endpoint | The square marks the end of the dashed construction guide. |
| Midpoint | The triangle marks the center of the guide span and leaves the draft and Sketch actions visible. |
| Endpoint at the compact minimum | The label opens to the left of the endpoint and stays clear of the Sketch Palette. |

The previous drawing tools showed a generic square at eligible endpoints.
The updated tool draws a distinct symbol and a readable label for the origin, endpoints and exact edge midpoints.
The nearest visible target uses an eight-point screen radius and keeps its label inside the canvas.
The native Circle workflow saved three centers after clicks that were offset from their intended targets.
The saved coordinates were (0, 0), (−40, −24) and (0, −24) mm.
The hover regression checks the rendered labels before placement, including the corners and edge midpoints of a closed rectangle.
The midpoint calculation also covers an arc whose authored through point differs from its midpoint.
The saved Sketch fit at 1280 × 800 and at the compact minimum with the browser and Palette visible.
Escape discarded the final compact test placement, and Studio closed after the review.

### Develop settings in Project units

| Full-window capture | What to inspect |
| --- | --- |
| Millimetre input at desktop size | The Wheel radius editor shows `72` under Value (mm) beside the selected Motion Behavior. |
| Invalid unit at 1280 × 800 | The error names the expected unit beside the retained input, and Apply stays disabled. |
| Metre JSON at the compact minimum | The same value is `0.072` with its Rust unit in the label. Apply, Cancel and Edit value remain visible. |

The original Develop editor opened manual lengths in metres while linked lengths and the Project status bar showed millimetres.
Native review opened the Differential Drive Project, validated Motion and changed Wheel radius from the linked 70 mm to a manual value of `72`.
The JSON view showed `0.072` and returning to the typed field restored `72`.
An incompatible time unit kept Apply disabled, and the final build identified the expected unit next to the retained input.
Applying and saving wrote `value="0.072"` for Motion while the Odometry radius retained its geometry link.
After switching the Project to metres and validating the saved System, the row displayed 0.072 m and the same editor reopened with `0.072`.
The linked Track width also displayed 0.46 m.
At the minimum width the browser collapsed to leave room for the graph, and the settings actions remained visible without scrolling.
The test instance closed after the review.

### CAD dimensions in Project units

| Full-window capture | What to inspect |
| --- | --- |
| Exact Hole preview at desktop size | The visible bore and the task summary agree on an 8 mm diameter. |
| Exact Hole preview at the compact minimum | The diameter, selected face, center coordinates, Cancel and Add Hole remain visible without scrolling. |

With millimetres selected, entering a bare `6` on the prior build produced a six-metre outline and a failed Hole preview on the supplier plate.
The updated task labels the Diameter and blind Depth fields with the selected unit and evaluates the outline and exact preview from the same input.
At 100% scale in native Studio, a bare `8` produced an 8 mm through hole and saved `diameter="8 mm"`.
The CAD history opened the saved bore as `8` in millimetres.
At 1280 × 800, changing the Project to metres showed `0.008` in the same Timeline field.
A negative edit kept Apply Dimensions disabled and displayed a validation message next to the field.
Replacing it with `0.007` regenerated the bore and saved `diameter="0.007 m"`.
The same native pass checked the metre labels and defaults in Hole, Fillet, Chamfer, Shell, Mirror and both linear Pattern directions.
At the minimum width the bore and confirmation remained visible, while the sides of the plate extended beyond the viewport after resizing.
The test instance closed after the review.

### CAD property editing and keyboard checks

| Full-window capture | What to inspect |
| --- | --- |
| Hole history at 1440 × 900 | The diameter expression shows its resolved value and unit convention. Suppress Feature has secondary emphasis. |
| Joint editor at 1024 × 640 | The linked Solids and reference names remain visible with Done above the status bar. |
| Snap increments at 1024 × 640 | The compact submenu shows the 25 mm translation increment and the rotation unit alongside the field labels. |

The original Joint footer overlapped the status bar.
The corrected editor reserves space for the footer and scrolls the advanced fields independently.
The original Hole editor showed a bare expression above its measured value and gave Suppress Feature primary emphasis.
The revised editor states how bare numbers are interpreted and gives Apply Dimensions primary emphasis when a draft is ready.

On macOS, editing Base to 320 mm and selecting Arm preserved the Base draft until Apply.
Following the Base reference from the Hinge kept its 90° draft open until Apply.
In the Hole history, Return outside the field preserved the 5 mm draft, Apply updated it, and Undo restored the original expression.
The translation snap field accepted 25 mm, Escape discarded an incomplete expression, and a normal Quit and reopen retained the setting.
Both disposable source files matched their original hashes after the checks.

### Robot V1 Scene transport and setup

| Full-window capture | What to inspect |
| --- | --- |
| Empty Scene at 1440 × 900 | The entry action and menu describe the System, Component and test-object choices. |
| Changed setup at 1024 × 640 | The warning stays beside Restart with changes below the clock and four playback controls. |
| Restart confirmation at 1024 × 640 | The pause outcome, complete local permissions disclosure and both actions are visible with the parent Scene. |

The original empty Scene action said Add a System although its menu also creates Components and test objects.
Add to Scene now describes the whole menu.
At compact size, choosing Box opened a placement preview, and Escape returned to the empty Scene without creating a Component file.
The original transport used a context-free Current label, and the compact warning split across rows.
Capture current appears when it fits, and Setup changed stays with its action.
The original Trusted Local restart dialog said Play.
The first corrected dialog clipped its last line at compact size.
The final dialog says Restart, describes what happens to a paused capture, and shows the full permissions disclosure above the footer.

On macOS, the saved Robot V1 stepped by its authored 1 ms interval and Reset capture returned its paused clock to zero.
An external edit to a disposable copy changed the interval to 2 ms and surfaced Setup changed.
Cancel kept the paused time and its original capture.
Trust and restart rebuilt the capture at zero while paused, and the next Step advanced to 2 ms.
Stop returned to Scene editing.

### Robot V1 USB wiring

| Full-window capture | What to inspect |
| --- | --- |
| Physical wiring at 1440 × 900 | The two Jetson USB routes identify the camera and RS485 adapter by Component name and exact endpoint. |
| Component interfaces at 1024 × 640 | One page scrollbar reaches both unused Jetson connectors and the final USB-to-RS485 adapter entries. |

The initial cable table showed raw addresses, so the two USB cables were hard to distinguish at a glance.
The updated rows show Component names first and preserve exact paths for source edits.
The first compact capture showed a scrollbar inside another scroll area.
The final layout scrolls the cables and Component interfaces together, and the last adapter entry was reached on macOS.

The saved Robot V1 System validated and its seed 7 measured-drive Scenario passed all three assertions.
The Jetson application built successfully with the existing two wheel Drivers on one RS485 bus.
The OAK USB connection is authored for the future native Provider, and its simulated RGB and depth support remains available.

### Welcome and Project creation

| Full-window capture | What to inspect |
| --- | --- |
| Folder results at 1440 × 900 | The chosen folder appears above one Robot Project and one standalone Scene. The footer shows how many items will be added to Recents. |
| Recents at 1024 × 640 | New Project is the primary action, and the Robot Project and standalone Scene have distinct labels. |
| New Project at 1024 × 640 | The template, destination preview, Optional setup and both footer actions are visible together with the parent Welcome screen. |

The original Welcome gave Project and standalone creation comparable visual weight and labeled folder discovery Scan.
New Project now leads the action list, and New Standalone identifies the separate route for reusable files.
The original folder search showed a System and its owned Component as two files.
The revised search combines them under the owning Project and preserves the independent Scene.
The first revised result repeated the full selected path on every row, so the final layout shows that folder once and uses relative paths for the rows.
The initial compact New Project capture cut off the generated folder name and crowded the template choices.
The final dialog spaces the choices and shows `welcome-test-robot/project.xml` below the parent folder.

On macOS, adding the two results left both source definitions and the Project manifest unchanged.
Field Robot opened directly to Drive System, and Open Project or File opened Test Floor as an independent Scene.
An empty folder showed a clear message and one Close action.
New Standalone opened an untitled Scene draft.
New Project created and opened the saved Robot Project, which also passed CLI validation.

### Robot V1 bill of materials

| Full-window capture | What to inspect |
| --- | --- |
| Robot V1 at 1440 × 900 | The two DDSM115s share a row with quantity two and three modeled materials. Verified part references sit beside their manufacturer. |
| Robot V1 at 1024 × 640 | Long names and secondary procurement text remain readable in the scrolling table, and Close stays visible. |
| Manufactured Motor Bracket | Two occurrences share a row. The planned PLA fabrication material appears separately from the default simulation material. |

The original Robot V1 table showed mixed materials as unavailable and only the DDSM115 had product metadata.
The first updated capture showed that a separate link line made purchased rows too tall.
Part numbers now serve as links, and the lighter secondary text and extra space below the last row keep the desktop table readable through the final item.
The short bracket report opens closer to its content height, reducing the blank area above Close.

The saved Robot V1 concept resolved to 11 distinct rows and 12 installed units.
Seven rows carry [verified product references](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/BOM.md#derived-system-bill-of-materials), and four retain unspecified procurement.
The chassis retains its estimated simulation materials and unspecified fabrication stock.
The separate bracket review used a disposable copy of the previously sliced mounting rig, with PLA recorded from the slicer's plan.
JSON and CSV agreed on quantities, occurrence paths, procurement classifications and modeled material names for both Projects.
The CLI regression tests passed for JSON and CSV and for the existing two-mount bracket workflow through attachment fit and 3MF export.

### Library model previews and resource details

| Full-window capture | What to inspect |
| --- | --- |
| Waveshare DDSM115 at 1440 × 900 | The actual wheel geometry sits above its capabilities, Solid and Joint counts, and authored mass. |
| Waveshare DDSM115 details at 1440 × 900 | Scroll to see the documented limits, Library source and definition version while Open Read-only stays in the footer. |
| Robot V1 System at 1024 × 640 | The composed assembly preview, capability labels and both footer actions remain visible with the compact parent Studio window. |

The original detail pane presented identity, capabilities, requirements and fidelity as continuous text without a model image.
The first native render left too much empty space around the wheel, and Studio flagged the shared `drive-api` Rust crate as an unavailable package.
The final framing enlarges the model within its fitted bounds, and discovery skips support directories without a resource definition.
The first Robot V1 capture showed long capabilities breaking inside their labels and widening the dialog content beyond the footer.
Capability labels now move to the next line as complete labels.
The detail pane groups source facts under Capabilities, Physical characteristics, Implementation availability, Documented model fidelity, and Provenance.
Physical counts include repeated Component occurrences, and mass appears when the entire assembly has current manual mass properties.
The preview uses the same authored geometry as the Studio viewport and follows the Library theme.
Open Read-only opened Robot V1 with Save disabled.
The focused checks covered catalog discovery, complete capability-label wrapping, physical characteristics, the existing placement and Scene picker flows, and offscreen rendering in both themes.

### Robot V1 Scene placement and free simulation

| Full-window capture | What to inspect |
| --- | --- |
| Placement at 1440 × 900 | The uncommitted Robot V1 preview sits on the ground, with the fixed barrier and viewport handles visible together. |
| Placement at 1280 × 800 | The occurrence name, placement mode and exact pose are adjacent to the model. |
| Placement at 1024 × 640 | Move, Rotate, Set on Ground, all six coordinates and both footer actions remain visible without scrolling. |
| Grab at 1024 × 640 | The selected chassis and wheels are clear of Quick View, and the toolbar tells the engineer how to start a drag. |

The original insertion dialog offered only a name and instructions to edit the pose after adding.
Its compact view clipped those instructions.
The revised flow uses the viewport placement review and previews the robot beside the fixed barrier before changing the Scene.
The first compact preview clipped the rotation row and said Component for the moving System.
The final preview identifies the moving System and puts Move, Rotate and Set on Ground on one row.
Cancel left only the barrier in the Scene.
Set on Ground lowered the lifted preview from a 120 mm to a 90 mm starting height.
Studio committed and saved the reviewed free placement at X = −180 mm and Z = 90 mm as one authored change.
The saved Scene passed validation with 24 definitions and 21 occurrences.

Play captured the saved Scene in managed Linux and ran the full Robot V1 assembly.
At pause, the CLI exported a 1920 × 1080 RGB frame and a 640 × 400 depth frame sampled at the same logical time.
The saved Scene remained byte identical after playback and the interaction attempts.
The compact Grab view now hides Quick View, which previously covered part of the selected chassis.
A held native press resolved to and acquired the captured chassis.
The [native Grab replay](#robot-v1-native-grab-replay) qualifies the subsequent drag, Step, Resume and release.

### Robot V1 native Grab replay

| Full-window capture | What to inspect |
| --- | --- |
| Body held at 1024 × 640 | The status acknowledges the stationary hold and explains the next action. |
| Queued drag at 1280 × 800 | The toolbar names Step and Resume while the unchanged clock and pose indicate that simulation is paused. |
| Active drag at 1280 × 800 | The status says how to let go, and the selected body remains clear of Quick View. |
| Released drag at 1440 × 900 | The robot remains selected at its observed pose and the toolbar returns to ready guidance. |

Grab previously resolved its hit after the drag threshold, which allowed a moving body to change between the press and the hit test.
The revised tool records the exact captured body and surface point at press time, then waits for pointer movement before sending a force target.
The active copy now says **Release to let go**, so it describes release of the grab independently of the playback controls.
The earlier automated-input attempts tracked idle drift while stale macOS alerts were taking focus.
After dismissing those alerts, the focused native run showed 312 mm and 281 mm of chassis travel along X across two drags on the final build.
Idle motion was about 3 mm per simulated second in the same authored ground setup.
The captured pose and tick were unchanged while each drag was queued.
Step advanced exactly one 1 ms tick with input held, and Resume produced the longer motion.
Release returned the tool to its ready state.
The saved Scene was byte identical after both runs.
Focused tests cover press-time acquisition, a stationary hold, queued input, force on Step and release outside the viewport.

### Reference-only release sources

| Full-window capture | What to inspect |
| --- | --- |
| Create Release at 1440 × 900 | The marker is visible in the Scenario behind the dialog, and its source is marked Reference only. |
| Create Release at 1280 × 800 | The standalone Build remains selected while the passing Scenario that uses the marker is disabled with an explanation. |
| Create Release at 1024 × 640 | Both artifact states, the reason and the footer actions fit without scrolling. |
| Saved release at 1024 × 640 | Confirmation identifies the ZIP, restoration record and exact Project entry to open. |

The first full-window review showed that a separate recovery note pushed the Build details below the scroll boundary.
Moving the status onto the source row recovered that space.
The two-artifact review exposed the same issue for the disabled Scenario's explanation, so the task now fits its contents after a source selection changes.
The native Scenario passed all three assertions.
Clearing the marker disabled its Scenario artifact, selecting the marker restored the previous artifact choice, and Save was disabled when no eligible artifact was selected.
Studio saved the ZIP from the compact window, and checksum inspection confirmed 76 included files and four reference-only records.
The CLI rejected a passing Scenario artifact that used the omitted source and left the selected ZIP destination empty.
The CLI rejected missing and modified source files, verified all four original files after restoration, reopened the extracted Project through validation and produced an identical ZIP on export.

### Release with an independently linked Project

| Full-window capture | What to inspect |
| --- | --- |
| Extracted Scene at 1440 × 900 | The locally owned indicator and independently linked calibration marker are visible in the viewport and Structure. |
| Create Release at 1440 × 900 | The SDK and named linked Project share one Included sources section below the selected application. |
| Create Release at 1280 × 800 | The source names and actions fit without scrolling. |
| Create Release at 1024 × 640 | The grouped source rows stay visible above the footer. |
| Saved release at 1024 × 640 | The confirmation shows the exact Project entry to open after extraction, beside the saved file name. |

The initial source details put the linked Project name below the scroll boundary even on the desktop window.
Combining the SDK and linked Project into one section brought both into view while preserving the original dialog size.
The saved archive retains the exact Scene reference, the marker Project's identity and files, and its license.
The CLI repacked the standalone release byte for byte from the extracted folders, and modifying the marker's license invalidated the original seal.
The managed Linux Scenario included the linked marker in its environment, passed all three assertions before export and passed all three again from the extracted release.
Studio opened the extracted Project, rebuilt it and saved a fresh ZIP from the compact dialog.
The CLI validated the Project extracted from that Studio ZIP.

### Versioned SDK release round trip

| Full-window capture | What to inspect |
| --- | --- |
| Create Release at 1440 × 900 | The Phoxal SDK version appears below the selected application while Develop shows its current build. |
| Create Release at 1280 × 800 | The source details stay grouped and the Save and Cancel actions fit without scrolling. |
| Create Release at 1024 × 640 | The SDK version, artifact target and actions stay visible together after resizing. |
| Saved release at 1024 × 640 | The result names the new archive and retains the two completion actions in the same position. |

The original stock Button Indicator build succeeded but release sealing rejected the Studio-supplied SDK.
The corrected flow retains the exact SDK and companion macro sources alongside the untouched authored manifests.
Both the simulation and Jetson build releases packaged 59 byte-verified SDK and macro files and repacked identically after extraction.
A Project using both a pinned Library and the SDK also repacked identically with an empty Library cache and no external SDK available.
Studio rebuilt the extracted Project with an unavailable SDK override and saved a fresh release at the compact window size.
The managed Linux Scenario used the archived SDK, passed all three assertions and preserved its exact report.
The CLI rejected changed SDK source against the original seal and rejected an incomplete bundled SDK while an installed copy was available.

### Release with an exact hardware candidate

| Full-window capture | What to inspect |
| --- | --- |
| Hardware release at 1440 × 900 | The Hardware Test workflow remains visible behind the dialog. Board, Linux architecture, logical Host and availability of a test report are legible at a glance. |
| Hardware release at 1280 × 800 | The dialog stays centred as the main window shrinks. The technical Rust target remains available on hover. |
| Hardware release at 1024 × 640 | Both footer actions remain inside the main window and the status text fits without scrolling. |
| Saved release at 1024 × 640 | The result names the archived file and keeps Reveal in Finder and Close visible. |

The initial compact capture clipped the dialog after resizing its owner.
The corrected native positioning recentres the task when the owner changes size and preserves manual resizing of the task itself.
The final copy gives the target and test report status separate lines in every reviewed size.
Studio saved the USB bench's Jetson Orin Nano build from the compact window.
The CLI packaged the same Jetson candidate and a Raspberry Pi 2B candidate from the corresponding saved Projects.
The Jetson release repacked byte for byte after extraction.
All three ZIPs preserved their input candidate files and their 72 recorded checksums.
The CLI rejected a Jetson candidate for the Pi target.
These are build, source-admission and packaging checks.
The review did not transfer to a Development Host or run the hardware application.

### Verifying an extracted Project release

The former receipt check returned success with zero files for a fully bundled release, including after its packed executable changed.
A fresh Button Indicator ZIP then exposed an SDK directory in the manifest that did not match the files actually packed.
The release now records the SDK directory from the captured source layout.

The corrected ZIP passed verification for 86 files covering the saved Project, SDK, a standalone simulation Build, and an independent passing Scenario capture.
The packaged two applications, two application lockfiles, and Scenario report matched their original files byte for byte.
A one-byte change to the standalone application failed verification at its exact path, and re-extraction restored a passing result.
The emulated GPIO hardware release passed verification for all 84 recorded files, including its candidate and test report.
A reference-only release reported the missing marker license and verified its 76 bundled files and four restored files after receiving the original marker source.

Studio opened the extracted Button Indicator and passed all three Scenario checks at seed 1 with the SDK override pointing to an unavailable folder.
The compact window kept the full Scenario title, read-only capture state, and passing result visible, with the model clear of Structure and the footer.
Studio closed after the review.

![Full compact Studio window showing the passing Scenario from the verified release](images/design-review-2026-12-03-release-verification/compact.jpg)

### Portable release with a pinned Library

| Full-window capture at 1440 × 900 | What to inspect |
| --- | --- |
| Create Release | The named release keeps the exact Rust target with the managed build and lists the Library dependency that will travel with the ZIP. |
| Release created | The success notice names the archive and keeps Reveal in Finder beside Close. Finder selected the new ZIP. |
| Offline Project dependencies | Project Settings identifies the bundled snapshot and the resolved Component with an empty Library cache. |

The first Dependencies review gave the alias and full commit more visual weight than the Component name.
The final layout leads with the name, states offline availability next to the pin, and keeps the full commit and UID available on hover.
The Create Release review shows which capture has a passing Scenario result and which is a standalone Build.
Studio saved a ZIP from a managed Linux build of the extracted Project with an empty global Library cache.
The CLI verified all 77 file checksums and re-exported the sealed build as an identical ZIP after extraction.
The extracted Project's managed Linux Scenario passed all three assertions with the Library cache still empty.
Its release contains the byte-identical Scenario report.
Withdrawing the bundled snapshot made the exact pin unavailable.
Changing a bundled license invalidated the source seal and wrote no ZIP.
The fixture included the SDK and its macros as Project-local Cargo inputs to exercise the existing source seal.

### Hardware candidate USB admission

Full Studio window at 1440 × 900 logical points

From a saved Project, **Test → Hardware → Build Candidate** produced a Jetson Orin Nano candidate with one USB grant.
The candidate card shows **1 USB device** directly beneath the target and System Host.
The capture shows the local build and its next step, connecting to a Development Host, without implying that execution is active.
The Development Host connection form still requires manual entry and is tracked under HW-06.

In an emulated ARM64 Linux guest, the same source-built Provider received and retained a verified Linux USB device descriptor on its first active callback while the USB device directory remained hidden.
Cold preparation succeeded with an existing advisory reservation and activation correctly rejected that reservation.
A 600 ms run returned `duration_elapsed` after 29 callbacks and a separate run returned `stop_requested` after nine callbacks.
The Host could reacquire the selected attachment after each run.
The fixture exercised a virtual USB serial device, with camera integration and physical equipment qualification still open.

### USB re-enumeration during Hardware Test

An emulated ARM64 Linux Development Host ran a source-built Jetson candidate with a confined USB Provider and a pair of reviewed identities for one USB connector.
Two emulated USB serial devices stood in for the boot and operating identities.
The baseline retained the disconnected descriptor after Linux moved the attachment from `001/002` to `001/004`, and the Provider faulted.
With the fix, the same Provider observed a retryable gap, acquired the operating descriptor at `001/004` within the same Hardware Test, and ran to the authorized duration.
The Host refused a replacement with an unreviewed serial number at that connector even though the device node was writable.
The fixture verified that the USB reservation could be reacquired after the successful run.
The rebuilt stable-device candidate also verified that a reservation blocks activation and can be reacquired after duration expiry or confirmed Stop.
Physical OAK initialization, streaming and typed camera frames still require a hardware session with the Library Driver described below.

#### Native library transfers on the reviewed descriptor

A separate Jetson candidate used Ubuntu's ARM64 libusb inside the hardware application sandbox, where `/dev/bus/usb` was absent.
It disabled discovery, wrapped the active grant with `libusb_wrap_sys_device`, read the USB serial string by control transfer, and wrote five bytes through the emulated device's bulk endpoint. [libusb descriptor ownership and discovery options](https://libusb.sourceforge.io/api-1.0/group__libusb__dev.html)
After the disconnect, the same Provider repeated those transfers on the approved operating descriptor and completed the same Hardware Test at `duration_elapsed`.
This verifies the libusb transport boundary with two emulated USB serial devices.
DepthAI firmware upload and frame acquisition remain unverified.

#### XLink descriptor entry points

An isolated prototype added separate boot and operating entry points to [DepthAI 2.32.0's XLink revision](https://github.com/luxonis/XLink/tree/b0be8f9d9d24eac43fbe4ac9313f9afe425c6dba) and cross-built them with libusb 1.0.30.
A Studio-built Jetson candidate called both entry points inside the hardware sandbox using a Host-admitted emulated USB serial device.
Both rejected the non-camera product with `X_LINK_DEVICE_NOT_FOUND`, the failed connect left its output link ID untouched, and the Provider still owned its descriptor afterward.
The candidate continued through the reviewed re-enumeration and completed at `duration_elapsed`.
This verifies the patched XLink refusal and descriptor ownership paths.
The prototype also cross-built the full DepthAI 2.32.0 library with a constructor that obtains each boot phase's descriptor from its caller.
A separate executable ran that constructor in the same kind of device-hidden Linux namespace with an inherited descriptor for the emulated serial device.
The constructor stopped after one request for the ROM descriptor and closed the descriptor it had taken ownership of.
Firmware boot and RGB and depth frame capture on the physical OAK-D Lite remain unverified.

#### OAK-D Lite Driver and Robot V1 build

A disposable Component paired a shared typed RGB and depth Driver API with a DepthAI hardware worker and the mapped simulation cameras.
A native macOS Scenario passed at 72 ms of logical time with fresh 640 × 360 RGB and depth frames from the simulation mapping.
The Scenario observed a red target about 0.95 m from the camera through the ordinary typed Behavior ports.
The managed Linux builder linked the prototype from captured native libraries and exported a Jetson Hardware Test candidate.
On an emulated ARM64 Host, that candidate rejected a reviewed USB serial device at the camera input and released its USB reservation after the fault.
A second managed Build compiled the patched DepthAI, XLink and C++ dependencies inside the offline Ubuntu builder from a captured source and firmware archive.
The recipe used one native compilation job at a time in the 2 GiB builder.
That candidate declared `libusb-1.0-0` and `libstdc++6` as runtime dependencies and repeated the same refusal and release checks on the emulated Host.
A disposable copy of Robot V1 built both ways, using captured native libraries and rebuilding them from the captured archive in the offline Ubuntu builder.
That System contains the camera Provider, both DDSM115 wheel Providers, and the typed depth obstacle, depth-guided drive and differential motion Behaviors.
Its candidate receipt lists the camera on `jetson/usb_2` and both wheel occurrences on the existing `jetson/usb` serial bus.
These candidates use a local prototype, and the Robot V1 candidate was verified at the build boundary.
The integrated Library Driver now uses the same descriptor approach and is covered separately below.

#### Packaging the OAK-D Lite bench

Studio sealed the camera bench candidate with its captured native source and firmware archive and created a local release ZIP.
All 75 files matched the size and SHA-256 recorded in the release manifest, including the exact native archive.
Re-exporting the candidate from the extracted Project produced a byte-identical ZIP.
The extracted Project also built a new Jetson candidate in the offline Ubuntu builder with the same USB and runtime package requirements.
Appending one byte to the native archive in a separate extracted copy invalidated the candidate's source seal and wrote no ZIP.

#### Integrated Library Driver

Studio built the saved Robot V1 for Jetson in the managed Ubuntu builder using the OAK-D Lite AF Library Driver and both DDSM115 Providers.
The first build fetched and verified 17 pinned vendor source and firmware inputs before starting the offline build.
The measured-drive Scenario passed at seed 7 through native macOS Hosts with the camera and Depth obstacle Behavior wired into the same System.
An emulated ARM64 Host ran the release-ready camera bench, refused a reviewed USB serial device as `InvalidMetadata`, and could reacquire its reservation after the fault.
The local release manifest covered 96 files, including all 17 native inputs, and every file matched its recorded size and SHA-256.
The extracted Project re-exported a byte-identical ZIP from an empty native-input cache, and changing one native input caused Studio to reject the export.
Physical camera boot, frame acquisition, and calibration measurements remain open.

The first Develop review showed a clipped Driver name, public mappings that competed with the selected camera route, and a settings panel with disabled actions.
The final review uses the short Component name, highlights the selected node's direct connections, and subdues unrelated wires while preserving their mapping style.
The read-only settings panel gives one Linux setup action and a Close button, with the selected Driver, Inspector, and workbench still visible.
Studio was closed after the native review.

| Full-window capture | What to inspect |
| --- | --- |
| Camera route at 1440 × 932 | The blue wire leads from `depth.frame` to Depth obstacle, while unrelated public mappings remain readable. |
| Driver setup at 1440 × 932 | The Inspector explains first-time Linux setup alongside the selected Driver and leaves its typed output ports visible. |

### Develop Hardware interface actions

The baseline showed `jetson.usb` and `probe.usb` as the primary text and gave connected rows no action.
The first revision made the actions available but left the name visually detached from its status and buttons at wide sizes.
The final table uses alternating row shading to keep each Component name, interface type, connection status and action aligned as one row.
The shared-bus check exposed a clipped dropdown label and unnecessary scrolling for seven interfaces, so the final action column reserves the dropdown width and the table shows short inventories in full.

| Full-window capture | What to inspect |
| --- | --- |
| Interface inventory at 1440 × 900 | The Component name leads each row, and its authored port name sits directly beneath it. Available and connected ports have different actions. |
| Existing cable at 1280 × 800 | Editing from the USB probe row reveals the existing cable and both endpoints. Cancel returns to the saved wiring. |
| Unavailable peer at 1024 × 640 | Connect preselects the spare USB host port. The second endpoint and Connect stay disabled with an explanation, while Cancel remains visible. |
| Shared bus at 1440 × 900 | Both cables are listed individually and **Connect another…** starts a draft with the shared port selected. All seven interface rows fit above the status bar. |

The offscreen Hardware workflow verified editing from a connected row, preserving software selection, rejecting an outdated draft, and disconnecting and undoing the authored cable.

### Robot V1 depth-triggered stop

Full Studio result at 1440 × 900 logical points

A disposable copy of Robot V1 routed the modeled 640 × 400 OAK depth stream through the Library Depth Obstacle Behavior and exposed the typed result on the Controller.
The ground Scene added a fixed barrier at X = 0.90 m and retained the 1920 × 1080 RGB stream.
The Scenario issued the wheel commands after a clear reading, then commanded zero velocity when a fresh reading fell below 480 mm.
The CLI passed all three assertions at seed 7.
A 475 mm reading from a frame captured at 850 ms triggered the stop at 863 ms.
Independent chassis truth measured 163 mm of travel and 17 mm of overrun, with the barrier centre still 737 mm ahead.
The chassis and wheel odometry both reported roughly 2.2 mm/s after settling.
At X = 3.00 m, the barrier produced no qualifying near reading before the drive deadline.

Studio passed all three checks at its displayed default seed 1.
The initial capture hid the assertion details in the collapsed result drawer, so the final capture expands the drawer while keeping the robot and barrier visible.
The first results also exposed Rust debug formatting in the test's authored descriptions, so the trial reports measurements and timestamps in engineering units.
The prototype has a simulation mapping and uses the Scenario to decide when to stop.
The next trial moved the stop decision into a reusable Behavior.

### Robot V1 depth-guided drive

Full Studio result at 1440 × 900 logical points
Compact result scrolled to the final assertion at 1024 × 640

The disposable Robot V1 assembly routed the typed depth estimate through Depth-guided drive and the existing differential Motion Behavior.
The Scenario issued one 0.25 m/s drive request and observed the result.
The first version issued a single short zero target and the chassis continued rolling at 167 mm/s after 300 ms.
With the bounded 0.35 s brake hold, a 478 mm estimate triggered the stop and independent chassis truth measured 17 mm of overrun, 738 mm of spacing to the barrier centre, and a final speed of 1.5 mm/s while the original request was still valid.
The same four assertions passed in native Studio at seed 1, in the native CLI at seeds 1 and 7, and in the managed Linux CLI at seed 7.
Moving the barrier to X = 3.00 m produced no obstacle stop before the request expired.
The focused Behavior tests cover stale and missing depth, request expiry, bounded braking, and the requirement for a new request after a depth stop.

The initial expanded Results drawer clipped the fourth assertion at 1440 × 900.
The revised default gives all four checks room while keeping the robot and barrier visible above them.
At 1280 × 800 all four checks remain reachable below the viewport.
At 1024 × 640 the drawer keeps the viewport visible, scrolls to the settling measurement, and shows that the Scenario issued exactly one Controller command.
That prototype used a disposable simulation mapping before the Library OAK Driver was available.

#### Saved Robot V1 depth-guided Scenarios

Full Studio window with the completed obstacle-stop Scenario

The saved Robot V1 routes its public drive request through Depth-guided drive and differential Motion to both DDSM115 Drivers.
The [Depth-guided stop](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/depth_stop.scenario.xml) and [Measured drive](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/drive_distance.scenario.xml) Scenarios use the normal Library System and its OAK-D Lite Driver.
Both passed with seeds 1 and 7 on macOS and managed ARM64 Linux.

| Scenario | Observed result |
| --- | --- |
| Depth-guided stop | A 478 mm frame captured at 850 ms triggered the stop observed at 872 ms. Chassis truth measured 17 mm of overrun and 1.5 mm/s after settling, with the original drive request still valid. |
| Measured drive | The two encoders reported +4.91 and −4.91 rad/s in their installed axes. Chassis truth showed 154 mm forward against 152 mm of odometry, followed by 20 mm of overrun and a settled speed of 3 mm/s. |

The full-window review showed all four checks below the rover and barrier.
The original completed view used space for an empty Actual speed field.
The rebuilt Studio keeps elapsed time, Completed, and Run again together, and reserves Actual speed for the playback state.
The review instance was closed after the final capture.

The same System built offline for Jetson Orin Nano.
Its candidate receipt lists the authored RS485 adapter for both wheel Drivers and a separate USB attachment for the camera.
Physical camera streaming and stopping are still pending a supervised session.

#### Forward camera coverage on Robot V1

In a managed free Scene with clear front depth, the original Controller reported `Driving` for reverse and in-place turn requests.
The simulated chassis moved approximately 36 mm backward during the reverse request.
Depth-guided drive now admits straight-forward requests with fresh clear front depth and reports distinct reasons for reverse and turning requests.
A turn that replaces active straight motion gets the same bounded zero-velocity hold used after a depth stop.

The saved [Forward camera coverage Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/drive_envelope.scenario.xml) observed the Controller and checked chassis truth independently.
Seeds 1 and 7 produced the same results in the managed CLI.
The saved Measured drive and Depth-guided stop Scenarios also passed at both seeds, and Mobile collector passed its ten transfer checks at seed 1.
With a 672 mm clear front reading, reverse and in-place turn requests produced 0.4 mm and 1.1 mm of chassis drift, respectively, and no yaw change at the displayed precision.
A fresh straight-forward request advanced the chassis 56.1 mm.
Replacing it with a forward turning request caused 6.9 mm of additional travel and a settled speed of 1.8 mm/s, with no yaw change at the displayed precision.

The first native result used debug-style state descriptions and displayed negative zero for very small yaw changes.
The final result names the reason in plain language, shows the measured travel and angle, and attaches each assertion to the chassis in Studio.
The Scenario name fits beside the Project and Scene identities without repeating the Project name.
The compact review found that the subject label overlapped capture freshness.
The corrected title row bounds the Scenario and participant labels independently of capture status so that its actions and labels remain readable.

Full Studio window showing the Forward camera coverage result and measured chassis response

Compact full-window result with the Scenario context clear of the capture status

#### Thin obstacles in the monitored depth region

In a disposable Robot V1 free Scene, a 4 mm post appeared in depth columns 328 through 332 at 450 mm.
The old coverage grid missed those columns and reported clear depth at 672 mm, above the 480 mm stop threshold.
Depth Obstacle now checks every pixel inside the monitored central region for a near return.
Reporting Clear still requires valid measurements on the coverage grid.

The saved [Narrow obstacle](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/narrow_obstacle.scenario.xml) and [Obstacle at the view boundary](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/partial_obstacle.scenario.xml) Scenarios use the project OAK-D Lite model and the same 4 mm post.
Both check the measured depth and independent chassis motion while a straight-forward request remains valid.
In the recorded edge frame, the post spanned columns 474 through 485 of the depth image, and columns 474 through 479 lay inside the monitored region.
The original grid would have reported clear depth at 672 mm on that same frame.
On seeds 1 and 7, the Scenarios reported 450 mm for the narrow post and 458 mm for the edge post.
Both measured 0.7 mm of chassis drift while the new command was held.
The wider Robot V1 Scenario suite passed at both seeds, and Mobile collector retained all ten passing transfer checks at seed 1.
The first full-window review showed a floating post and repeated the same long wording in the Scenario and Scene labels.
The final fixture places the post on the ground, and Studio shows the test intent separately from the short Scene name.

Full Studio window showing the ground-mounted boundary post and the two passing depth and motion checks

Compact full-window result with the Scenario title, Scene name, and both measurements visible

#### Editable Robot V1 from the Library

Create Project review over the full Studio window
Project Settings over the editable System
Full Studio result for the copied Measured drive Scenario

The copy review initially showed the Library version twice and summarized what would be copied using file counts alone.
It now lists Measured drive and Depth-guided stop by name before creation and states that the pinned Library is saved with the Project.
The [Robot V1 Project manifest](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/project.xml) declares seven owned definitions, including both Scenario environments and their passive barrier.
The review used an isolated Library release fixture tagged `v0.0.6`.
The editable copy contained 274 files and showed 20.7 MB in the review, including the exact Library snapshot shared by the System and the two Scenario programs.
Studio opened the editable System and listed both trials under **Related Scenarios**.
Project Settings explains why the bundled snapshot stays fixed and confirms that it is available offline.
Measured drive passed all four checks at seed 1 in the Studio viewport, with the distant barrier visible and the measured travel and odometry displayed in millimetres.
The Studio review instance was then closed.

Both Scenarios passed four checks apiece at seed 7 with managed ARM64 Linux after moving the Project and using an empty Library cache.
Depth-guided stop measured 17 mm of overrun and a settled speed of 1.5 mm/s after a 478 mm reading.
Measured drive showed 154 mm forward against 152 mm of odometry.
The simulation release ZIP retained both managed Linux runs as separate qualification records.
All 156 captured files matched their recorded sizes and SHA-256 digests.
Both Scenarios then passed again at seed 7 on macOS from the extracted ZIP while the original Project was moved aside and the Library cache was unavailable.

### Vacuum pick and transfer

Full Studio result at 1440 × 900 logical points
Compact result scrolled to release at 1024 × 640

The [saved Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/ur5e-vacuum/vacuum-transfer.scenario.xml) uses the Library UR5e and vacuum tool through their typed Controller ports.
It checked engagement in free air without holding, observed Holding 28 ms after physical contact, and measured 100 mm of lift and 204 mm of transfer while holding.
The cup reported Holding at the first release command and Released 26 ms later.
The puck settled in contact with the tray floor, 15 mm and 9 mm from the tray centre along its two horizontal axes.
All four assertions passed at seeds 1 and 7 on macOS and managed ARM64 Linux.
A disposable seed 7 control held the vacuum command on through the release stage.
It passed the three preceding checks and failed the release assertion.

The initial viewport appeared to suspend the arm and workbench, raw occurrence identifiers showed in the tree, and every check used the final simulation time.
The final bench stands on the ground, the tree identifies the flange, arm, tool and Scene participants, and each check shows when its stage finished.
At 1280 × 800 all four checks and the workcell fit in the viewport and drawer.
At 1024 × 640 the drawer scrolls to the release result while leaving the workcell and elapsed time visible.
The native Studio instance was closed after review.

The two Robot V1 Scenarios and the UR5e egg-grip Scenario also ran at seed 7 from an isolated copy of the bundled Library and SDK, alongside the vacuum Scenario.
Their fixtures now live with the relevant Systems, so execution does not rely on the repository's `examples/` tree.
This fixed bench qualifies a controlled transfer with a rigid payload and known poses.
The fixed load bench below qualifies overload and recovery separately.
A mobile collection mechanism and physical measurements remain open.

### Vacuum load limit

Full Studio result at 1440 × 900 logical points
Compact result scrolled to recovery at 1024 × 640

The [fixed load bench](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/fixtures-and-terrain/vacuum-load-bench/README.md) mounts the same Library cup used in the UR5e transfer.
The Scenario withdraws a removable plate from under a 4.38 kg steel load while leaving the cup in place.
The modeled weight of 42.9 N exceeds the cup's 30 N holding limit.
The cup reported Failed 50 ms after withdrawal, and the load dropped 41 mm onto the workbench with less than 0.1 mm of cup movement.
The failure stayed latched until the command expired.
The Scenario observed Released 14 ms after expiry and Engaging on a fresh request while the payload remained out of reach.
The four checks passed on macOS and managed ARM64 Linux with seeds 1 and 7.
A seed 7 control changed only the load material density to produce a 0.67 kg load of the same shape.
It stayed Holding after plate withdrawal and moved roughly 1 mm, so the control failed the expected-overload assertion.

The original title clipped in the document switcher.
**Vacuum load limit** fits at all three reviewed window sizes.
At 1440 × 900 and 1280 × 800, the fixture and all four checks are visible together.
At 1024 × 640, the drawer scrolls to the recovery checks while the cup, payload and elapsed time remain visible.
The amber setup warning explains that the bench uses unmodeled external simulation power and has no Battery telemetry.
Studio was closed after review.

### Collector shoulder

Full Studio result at 1440 × 900 logical points
Compact result scrolled to the expiry check at 1024 × 640

The [collector shoulder](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/robotics/collector-shoulder/README.md) connects the existing Joint Position Behavior to the Library 12 V DC Gearmotor through the standard Motor and Encoder ports.
A rigidly mounted link carries the Library vacuum tool 125 mm from the shaft on a grounded bench.
The link, cup and encoder agree at +0.750 rad and −0.650 rad, and the link remains at the second angle when the Scenario requests +1.5 rad outside the configured travel.
When a 140 ms request expires during movement, the measured link speed declines from 1.44 rad/s to 0.93 rad/s, and the link ends 0.69 rad from the target.
A seed 7 control extends the request to 600 ms and fails the expiry assertion as expected, with speed rising from 1.44 rad/s to 1.53 rad/s instead.
The normal Scenario passed at seeds 1 and 7 on macOS and managed ARM64 Linux.

The result text initially showed negative zero near rest and said speed fell even when the control showed an increase.
The final capture shows zero at the displayed precision and lists the two measured speeds directly.
The expanded Structure tree identifies the two mounts, motor, link and vacuum tool.
All four checks remain visible at 1440 × 900 and 1280 × 800.
At 1024 × 640, scrolling reveals the expiry measurement while the rig and assembly labels remain visible.
Studio was closed after review.

This bench qualifies the loaded swing axis in simulation.
The Mobile collector reuses that axis in the rover trial below.

### Mobile collector approach and pickup reach

Shoulder mount in the full Design workspace
Pickup, clearance, and hold checks at 1440 × 900
Compact result and resolved Controller commands at 1024 × 640

The [Mobile collector Project](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/README.md) mounts the bench-qualified arm on the left rear of Robot V1.
The saved attachment fit reports contact between the chassis and motor housing without a gap or interference.
The bill of materials lists the loaded arm's Components, and the link exported as a millimetre 3MF.

The first loaded run missed the pickup centre by 13 mm with the station positioned from the unloaded base's stopping position.
Repositioning the station to match the measured loaded stop put the cup 0.1 mm from the pad centre and 10.2 mm above it.
The depth guard stopped the rover after a fresh 473 mm reading.
Chassis truth measured 173 mm of travel and 18 mm of overrun.
During the swing, the cup and link cleared the deck by at least 17 mm and 62 mm, respectively, and the chassis drifted at most 5.3 mm.
No modeled fixture contact was observed.
A blocked start issued only the stow request.
A missing stop issued stow and the finite drive request, then withheld pickup.

All eight checks passed at seeds 1 and 7 on macOS and at seed 7 on managed ARM64 Linux.
An editable copy from an isolated Library release fixture retained its Scenario, and it passed again after moving the Project and running from its extracted release ZIP with the installed Library cache unavailable.
The release contains the simulated run and its recorded source.

The first mount view showed metres even though the published Project specified millimetres, and its applied-state copy told the engineer to use an unavailable Cancel action.
The revised copy retains the Project unit, and the mount Inspector labels the Parent and Attached offsets with **Done** in the applied state.
The first result frame made the barrier dominate the view, so the final captures frame the rover and cup closer and keep the pickup station named in the Structure panel.
The full viewport and result drawer were reviewed at 1440 × 900, 1280 × 800 and 1024 × 640.
At compact size scrolling keeps the rover, final hold measurement and three resolved Controller commands visible together.
Studio was closed after review.

The [Collect and deliver Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/transfer.scenario.xml) supersedes this earlier reach-only trial.

### Mobile collector pickup and tray delivery

Receiving tray mount in the read-only catalog Project
Puck in the tray and final checks at 1440 × 900
Release and floor contact at 1024 × 640

The [Project](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/README.md) mounts a 45 mm vertical lift, the loaded shoulder and a receiving tray on Robot V1.
The guide, carriage-to-shoulder, and tray mounts all showed contact without a gap or interference.
The Scenario raises the arm before driving and verifies that the depth guard stops the rover before the cup can lower.
The first transfer ran beyond the original brake hold and exposed rover creep.
The collector now renews zero wheel velocity for up to 10 seconds after the guarded stop, with the original depth and drive admission rules unchanged.

| Observation | Result |
| --- | --- |
| Depth stop | A fresh 480 mm reading stopped the active request. The rover travelled 165 mm and overran the trigger position by 18 mm. |
| Contact and grip | Vacuum engaged in free air without holding. Holding arrived 19 ms after contact with the puck. |
| Lift and swing | The arm raised the puck 35.4 mm and carried it 133 mm sideways, with at least 18.6 mm of rim clearance. |
| Release and settling | Release arrived 16 ms after the request. The puck contacted the floor and settled 0.3 mm forward and 9.5 mm to the right of the tray centre. |
| Chassis hold | Peak drift was 5.7 mm with no fixture contact. |

A blocked route resulted only in raise and stow commands, and a distant barrier resulted in one finite drive request without pickup.
Moving the puck away caused the grip check to fail before the tray swing or release.
Native macOS seeds 1 and 7 passed all thirteen checks.
The editable Library copy passed seed 7 in managed ARM64 Linux with the installed Library cache unavailable.
The release ZIP retained the typed lift package and the exact simulation receipt.
All 173 archived files matched their recorded hashes, and the Scenario passed again from the extracted Project on macOS after the original copy was moved aside.

The first catalog Inspector looked editable even though the System was read-only.
The revised Inspector shows named endpoints and read-only measured axes with the Project's millimetres and degree rotations.
It preserves the clean source state and offers **Done**.
The native viewport run passed 13 checks at seed 1.
The default perspective made the puck difficult to see, so the final full-window capture enlarges the tray while keeping the result drawer and scene context in view.
The 1280 × 800 and 1024 × 640 windows retained the result and navigation controls.
Studio was closed after review.

In this trial the Scenario sequenced the public actuator commands.
The onboard trial below uses the same station and tray with the robot in charge of the collection sequence.

### Mobile collector onboard collection

| Full Studio window | What to inspect |
| --- | --- |
| Develop Graph at 1440 × 900 | The selected `collect` public mapping leads to `collection.request`. The Inspector also lists the collection state and tray occupancy mappings. |
| Managed test result at 1440 × 900 | The yellow puck is visible in the teal receiving tray. The read-only capture shows all nine checks passed and names the fresh depth stop. |
| Command receipt at 1024 × 640 | A closer view keeps the puck visible beside the chassis hold check and the receipt for one requested and resolved Controller command. |

The first Develop capture reused the Scenario name for the Behavior, and the Graph truncated it.
The Behavior now appears as **Collection** in Develop, while **Collect and deliver** identifies the Scenario in Test.
At Graph fit, the Inspector preserves the exact public endpoint names beside the selected mapping.
Running **Validate** exposes the typed minimum and maximum travel settings and their descriptions.
The minimum opens in a labelled metre field, and Cancel leaves the authored value intact.
The application still displays declared Rust units in that editor, so the metre field differs from the Project's millimetre convention used in Design and Test.

The default Test camera gave the barrier more screen space than the puck.
The review kept the wider view for the complete station and moved closer for the compact receipt.
At 1280 × 800, the completed capture retained the result summary, the floor contact detail, and the navigation controls.
At 1024 × 640, the results drawer still scrolls to the command receipt without covering the tray.
Studio was closed after review.

The Scenario sends a single `Start` request to the robot and checks stopping, contact, clearance, release, containment, and rest using observations independent of the Behavior's decision.
The Behavior waits for a new load measurement after release and requires sustained tray occupancy before reporting **Delivered**.
The simulated tray Driver samples floor force and carries forward the original sample timestamps and 40 ms validity window.

| Native macOS, seed 7 | Observation |
| --- | --- |
| Guard and stop | The 475 mm depth reading triggered the guard. The rover travelled 171 mm, overran the trigger position by 18 mm, and settled before the cup lowered. |
| Contact and transfer | The cup held the puck 18 ms after contact. It lifted 35.9 mm, carried 131 mm sideways, and cleared the rim by at least 19.3 mm. |
| Release and hold | The full footprint was inside the tray at release. The puck settled on the tray floor about 2 mm from centre. Peak chassis drift was 9.3 mm with no fixture contact. |

Native macOS seeds 1 and 7, a relocated managed ARM64 Linux seed 7, and the native replay from the extracted release all passed nine checks.

The owned Library copy contains the Behavior and the tray Driver, and the release includes the exact managed Scenario receipt.
The replay used the bundled source after moving the original copy aside, with the installed Library cache unavailable.
All 183 files recorded in the release manifest matched their byte counts and SHA-256 digests.

Six native controls each issued one request and passed their independent check for withheld motion, pickup, or delivery.
A blocked route and an occupied tray prevented the rover from starting.
Unavailable depth, a missing guarded stop, and a fresh guarded stop after just 69 mm prevented pickup.
A displaced puck prevented grip, transfer, and release.
The physical lift, tray sensing, and supervised loaded-rover qualification remain open.

### Mobile collector loaded Abort and Reset

The [Abort a loaded pickup Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/abort-loaded-pickup.scenario.xml) sends `Abort` after measuring an 8.0 mm puck lift with cup contact and a Holding grip.
The Controller reports **Recovery required** with reason **Aborted**.
It refuses an early `Reset` and a subsequent `Start`, with 0.0 mm of measured planar chassis drift across the refusal window.
The simulated vacuum releases when the active command expires.
A separate `Reset` returns the collector to Idle after current grip, tray and standstill readings arrive.
The regression test reproduces feedback loss during transfer and rejects each of the three older readings independently.
Seven Collection unit tests, five Scenario checks at seeds 1 and 7, and ten normal delivery checks at both seeds passed.

| Full Studio window | Observation |
| --- | --- |
| Recovery results | The desktop viewport frames the collector and leaves room for all five checks and the five resolved Controller commands. |
| Compact test setup | The scenario name, seed field and **Run in Viewport** button fit with the complete workbench visible behind the dialog. |
| Compact capture | The subject role uses **System** to fit beside the Scene and capture status. Expanded Test results show all five checks and the command receipt. |

The first viewport framed the whole barrier before the collector, so the results review framed the robot and expanded the checks.
The first compact capture truncated the subject role.
Studio now uses the shorter role when the full label does not fit and retains the complete name and role in its tooltip.
Recovery under a physical grip or feedback fault still needs supervised qualification.

### Mobile collector grip loss under load

The [Grip loss during pickup Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/lose-grip.scenario.xml) waits for the cup to lift the puck 8.0 mm before applying a 40 N downward force for 25 ms.
This exceeds the modeled cup's 30 N holding limit.
After losing contact with the cup, the puck fell 8.6 mm and never touched the tray floor.
Peak planar chassis drift was 0.3 mm during the 300 ms observation window.
The simulated grip reported **Failed**.
Collection reported **Recovery required** with reason **Grip lost** before entering release or delivery.

The initial test result repeated expectations on passing rows.
The revised details report measured lift, separation, grip state and chassis drift, and identify the observed failure if recovery diverges.
In the full Studio window, an expanded Test results tray keeps the four checks and the applied force receipt visible alongside the captured rover.
At compact width, the expanded results keep the Scenario and capture status visible with the full check details.

| Full Studio window | Observation |
| --- | --- |
| Grip loss results | The four checks, captured rover and force receipt show how the fault was introduced and how the robot responded. |
| Compact grip loss report | The results fit with the shorter subject label and the force receipt visible. |

Managed seeds 1 and 7 and the native Studio viewport run passed all four checks.
The Collection unit suite separately withholds shoulder, lift, odometry and grip feedback during a loaded transfer.
Each outage immediately stops actuator renewal and latches **Recovery required** with reason **Feedback unavailable** after the feedback grace period.
Restoring the signal does not resume transfer.
The applied force and feedback tests establish simulation and unit behavior respectively.

### Mobile collector lift feedback outage

The [feedback outage fixture](../tests/fixtures/workbench/collector-feedback-outage/feedback-outage.scenario.xml) uses a disposable copy of the Mobile collector Project with a switchable relay on the lift position route.
The relay preserves the source measurement time and deadline, and the original lift encoder continues to publish throughout the interruption.
The ordinary Library Project exposes only its normal Controller ports.

The baseline reported **Grip lost** as the vacuum command expired during missing lift feedback.
Collection now checks for an outage before classifying a grip failure during transfer.
The test confirms **Feedback unavailable** after the relay stops forwarding, no resumption when measurements return, and **Idle** after a separate Reset.
The rover drifted 0.1 mm across the interruption and restoration, below the 12 mm motion limit.
The grip loss Scenario with healthy feedback still distinguishes an actual loss of grip.

| Full Studio window | Observation |
| --- | --- |
| Outage and recovery results | The capture shows the live-encoder check, fault reason, restored feedback and explicit Reset beside the rover. |
| Compact test setup | The setup identifies the Scenario and Rust test program, with seed and run controls visible over the workbench. |

The first setup showed the Rust program ID as the primary Structure label and repeated it in the run dialog.
Structure now shows **Test program**, and the dialog shows the Scenario name and **Rust test program**.
The program ID remains available in the Structure tooltip.
The Scenario passed in the native viewport and at managed seeds 1 and 7.
Run the integration check against a provisioned managed environment.

```sh
cargo test --manifest-path studio/Cargo.toml -p phoxal-studio --test cli \
  collector_distinguishes_feedback_outage_from_grip_loss -- --ignored
```

### Simulation startup

| Full Studio capture at 1440 × 900 | What to inspect |
| --- | --- |
| Preparing the test program | The centered overlay shows an indeterminate spinner, the stage and Cancel preparation. The authored rover, barrier and participants remain in view. |
| Initializing the world and Driver Hosts | The stage changes as the worker initializes. The transport clock waits for simulation time. |
| Running the same test | The overlay clears when the captured world is available. The read-only badge and live transport controls then appear. |

Before the fix, the same native **Run in Viewport** action removed the geometry and left only a small preparation label by the clock.
The updated presentation retains the setup geometry and its participant list until the first usable observation.
The centered card stays inside the viewport and leaves Return to setup, the rest of the window chrome, and the surrounding scene visible.
The managed collector test passed all nine checks.
Free **Play** from the same setup showed the shared initialization overlay and reached **Simulation · Running**.
Studio closed after the review.

### Scene-first free simulation

| Full Studio capture | What to inspect |
| --- | --- |
| System Test at 1440 × 900 | **Default ground** and **Set up simulation** lead the workflow. Automated tests sit below under **Saved Scenarios**. |
| Scene chooser at 1280 × 800 | The same dropdown offers offline ground, a local file, the Library and declared Project Scenes. |
| Linked placement at 1024 × 640 | Robot V1 is a linked definition. Its name, exact placement, and both footer actions remain reachable in the compact viewport. |
| Free playback at 1440 × 900 | Structure identifies the Pickup and delivery station, Mobile collector **Under test**, and the independent Scene fixtures. |

Previously Test showed separate Try and Scene entry points with similar guidance.
The revised landing gives the current System one Scene chooser and separates saved tests.
The first placement action did not activate viewport handles.
**Position System** now selects the test subject and turns on its transform controls.
Library Systems initially required a Project dependency even during temporary placement.
The temporary setup now links to the installed definition read-only without changing Project dependencies.
At compact size the moved participant can extend beyond the current camera view.
The two-System review used **Frame all** to include both robots.
The first playback view used the temporary document name for Environment and called the test subject Free.
Runtime Structure now retains the chosen Scene label and places the System **Under test** first.

Native review exercised Default ground, the Project's pickup station and the Library's Packaging bench.
The Packaging bench ran with the Mobile collector and an independently placed read-only Robot V1.
**Close setup** returns to the System's Test chooser.
Studio closed after the review.

### Three-wheel rover and loaded transfer

| Full Studio capture | What to inspect |
| --- | --- |
| Caster in Design, 1280 × 800 | The tread edge and steel fork are distinguishable against the dark viewport. The Structure tree names both passive rotational Joints and both fixed fork mounts. |
| Collector after delivery, 1440 × 900 | **Frame Robot** brings the puck and receiving tray into view while the results drawer shows **Passed · 10/10 checks**. |
| Collector after delivery, 1280 × 800 | The framed collector and the delivery verdict stay visible alongside Structure. |
| Collector after delivery, 1024 × 640 | The compact window keeps the result, run action, and complete robot in view. |
| Measured support, 1024 × 640 | Maximized **Test results** shows tilt and time without support for each wheel on a separate row from the clearance check. |

The first caster review exposed raw fork mount identifiers and low contrast between the rubber tread and the viewport.
The final model gives both mounts plain labels and lightens the tread while keeping it distinct from the fork.
The initial Scene view kept the whole station in frame and made the puck hard to see.
The final review framed the collector and checked the full application window at each size.
The read-only catalog Project exposes its saved test through the **Mobile collector** menu beside **System Assembly** in Design.
The collector guide now identifies that route.
Studio closed after the review.

The fixture uses level ground, one modeled 47 g puck and the authored pickup station.
On seeds 1 and 7 the puck moved 138 mm sideways while held, with 18.1 mm minimum clearance over the rim during transfer.
The 2.65 s hold reached 0.09° peak chassis tilt, and none of the three tires lost measured support.
Peak chassis drift from the start of pickup was 7.0 mm.
The puck settled 4.8 mm from the tray center.
Measured drive, depth-guided stop and the DDSM115 speed and brake profile also passed on both seeds.
Robot V1's neutral-ground reference uses a 0.5 ms step and stayed within its existing 50 mm drift limit over ten simulated seconds.
A focused unpowered test verified rotation around both caster axes under a force at the tire.
Physical caster selection, measured motor response and loaded hardware stability remain open.

### Connections in captured Structure

| Full Studio capture | What to inspect |
| --- | --- |
| Previous compact Structure, 1024 × 640 | The attachment rows fill the panel above the collector's Components. |
| Component-first Structure, 1024 × 640 | Chassis, rear caster, lift, arm and drive wheels are visible as soon as the capture opens. |
| Collapsed Connections, 1440 × 900 | The fifteen attachments take one row under the Components. Scene participants remain separate. |
| Attachment revealed from the viewport, 1280 × 800 | Selecting the rear caster marker opens the owning group, scrolls to the selected attachment and opens its read-only Inspector. |

The collector passed all ten native Scenario checks during the review.
Collapsing **Connections** after inspecting the rear caster mount kept the attachment and its framing action in the Inspector.
The first Inspector capture called the connection a fixed joint.
The final Inspector uses **Attachment**, matching the viewport reference and the authored object.
The offscreen twin-arm check exercises selection, collapse, and reveal by full occurrence path for two copies of the same arm.
Studio closed after the review.

### Inspecting the Solid from a failed check

| Full Studio capture | What to inspect |
| --- | --- |
| Failed height check, 1440 × 900 | The failure reports the measured height, signed error and tolerance, with **Inspect Test cube** immediately beneath it. |
| Failed height check, 1280 × 800 | The check action and logical timestamp fit within the results drawer. |
| Linked Solid, 1024 × 640 | The exact Solid is selected in Structure, framed in the viewport, and shown beside the failure and its run data. |

The original result reported a failing height check and its tolerance but gave the engineer no direct route to the cube.
The disposable fixture expected a height of 500 mm.
Studio reported 49.9 mm at 0.600 s and the inspection action opened the exact captured Solid.
The retained capture can still be inspected when the current inputs change, as indicated by **Outdated** in the compact capture.
The compact review kept the result, viewport and read-only Inspector visible at the same time.
The offscreen check also exercises background results, returning to the same report, and showing a recorded observation for a mismatched Run generation.
Studio closed after the review.

### Frame Robot and Follow Robot

| Full Studio capture | What to inspect |
| --- | --- |
| Robot menu at 1440 × 900 | The menu names the selected occurrence before listing **Frame Robot** and **Follow Robot**. |
| Follow before motion at 1024 × 640 | The toolbar names Right rover as the follow target, with the fixed Left rover providing a spatial reference. |
| Follow after motion at 1024 × 640 | Right rover keeps the same screen position and scale while the fixed Left rover moves across the view. |
| Framed rover at 1024 × 640 | **Frame Robot** fits the selected System, with Quick View along the lower edge and clear of the model. |

The first menu header crowded the actions and follow state hid the target name in a tooltip.
The updated menu uses the shared inset heading, and the viewport toolbar names the followed occurrence.
The compact Quick View originally obscured part of the framed body.
The compact layout drops the card to the lower edge and caps its width relative to the viewport.

The disposable native Scene used two independent instances of one System, with Left rover fixed and Right rover free in a controlled horizontal gravity field.
Live pose readings showed Right rover move from X = 3.347 m to X = 4.621 m between the paired captures.
The camera tracked the 1.274 m displacement, and the two captures retained the same perspective and framing scale.
The multi-System menu prompted for a Structure selection when no primary or selected System was available.
**Stop following** held the current view at 1024 × 640, and **View → Frame all** released follow at 1280 × 800.
Studio closed after the review.

### Paired contact sensor

| Full Studio capture | What to inspect |
| --- | --- |
| Contact editor at 1024 × 640 | **Measure against** shows Plunger while the mounting Solid, geometry and Apply action remain visible. |
| Captured contact at 1280 × 800 | Run data names both Solids and shows a fresh **Clear** reading while the housing rests on the ground. |

The first compact review exposed a picker that stayed open after selection and covered the next setting.
Using the shared choice control closes the menu immediately and keeps Apply reachable.
At middle size, the Run data dock left space for only part of the generic viewport status text.
The toolbar now reserves that space for actionable Grab feedback or an active follow target.

Native review applied the pair in the Component editor, saved the source and played the containing Scene with System self-collision disabled.
The physics regression adds a bounded 65 N stimulus through the solver to verify contact closes, produces signed force and opens when the passive spring returns the plunger.
The ordinary whole-body binary sensor continues to report ground contact throughout.
Studio closed after the review.

### Composed Button Indicator

| Full Studio capture | What to inspect |
| --- | --- |
| Free simulation at 1440 × 900 | **Grab active** accompanies the compressed orange plunger and the amber light on the housing. |
| Scenario results at 1440 × 900 | The named panel, three passing checks and the timed force and release are visible together. |
| Scenario results at 1024 × 640 | All three checks and the mechanism remain visible, with physical inputs available by scrolling. |

The first Scenario report showed raw occurrence identifiers and metre values for plunger travel.
The example now gives both occurrences visible names and reports plunger height in millimetres.
The first free run had a valid light reading but no visible emitter lens.
A 4 mm emitter radius makes the active light visible.

The native viewport run passed 3/3 checks with the default seed.
The CLI run with seed 7 measured 21.60 lx under the applied force and 0 lx after release.
In free simulation, dragging the plunger with **Grab** changed the emitted-light signal from 0 to 1, and releasing changed it back to 0.
The paired contact regression also verifies automatic force expiry and spring return.
Studio closed after the review.

### Composing the Button switch from the CLI

The initial grouped CLI dry run rejected the operations for passive mechanics, a Contact sensor, and its Button port provider.
The rehearsal started with a disposable copy of Button Indicator from which the plunger Joint, sensor and Button mapping had been removed.
The CLI recreated all four records in one batch and retained the Light mapping on its existing port.
The dry run and apply returned the same revision.
The original Driver, Behavior, System and Scenario checksums matched after the edit.

In the native Component, **Open Simulation** was initially disabled because the plunger had no Joint.
Applying the same batch to the open Project through the CLI made the plunger Joint and Contact sensor visible and enabled **Open Simulation**.
One Undo restored the loose-part guidance.
One Redo and Save produced the same XML as saved CLI apply.

The first compact Contact sensor Inspector offered force measurement despite the binary Driver mapping.
The revised Inspector names the mapped `button.pressed` output and offers only explicit contact pairs.
The compact review keeps the plunger, contact pad, housing and the Inspector's Done button in view.

The existing Scenario passed the start, press and release checks at seeds 1 and 7 through managed Linux.
Both trials measured a minimum of 21.60 lx during the press and 0.00 lx after release.

![Full compact Studio window showing the paired contact sensor and its mapped Button output](images/design-review-2026-12-03-cli-switch/contact-inspector.jpg)

### Emergency-stop proxy and Controlled Rover switch fixture

| Full Studio capture | What to inspect |
| --- | --- |
| Proxy held at 1440 × 900 | **Grab active** and a fresh **Detected** state identify contact between the mushroom head and switch housing. |
| Proxy released at 1024 × 640 | The same sensor returns to **Clear**, and the model and contact status remain legible with Structure and Run data open. |

The first compact capture truncated the mushroom head and contact labels and placed the Scene label over the head.
The shorter **Mushroom head** and **Contact state** labels fit, and the viewport omits annotations that would cover their own model or leave only an ellipsis in the toolbar.

The bench used the Library's actual GLBs with System self-collision disabled.
The paired mushroom cap and collar still made contact under Grab and separated on release.
The bench uses external simulation power, and the switch represents momentary contact only.
The Controlled Rover intervention passed 5/5 checks at seeds 7 and 11 using the composed switch and a timed Solid force.
Robot V1 advanced 20 simulation steps with no Host faults, and Mobile Collector passed 9/9 checks in its transfer Scenario at seed 7.
Studio closed after the review.

### Shared switch interaction after Button cleanup

| Full Studio capture | What to inspect |
| --- | --- |
| Press held at 1440 × 900 | Grab holds the plunger against the pad, the paired Contact sensor reads **Detected**, and the emitter is visibly on. |
| Released at 1024 × 640 | The plunger springs back, the sensor reads **Clear**, and the emitter is off. |

The first review exposed the raw housing and pad Joint IDs in Structure.
The example now displays **Housing** and **Contact pad mount** at both window sizes.
Native playback confirmed the emitted-light signal changes through the typed Button port after removal of dedicated Button physics, sampling and viewport input.
The force regression also verifies that the spring mechanism moves and returns when the Contact sensor has no electrical supply.
Studio closed after the review.

## December 1, 2026

These captures show one native macOS build from `fcbc226c` at 100% interface scale.
Sizes below refer to the Studio content area in logical points.
The review used disposable Systems and an L-shaped bracket with a saved Sketch and a linked extrusion.
The linked Design Workflow Review defines the nine review areas below.

### Creation and editing

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Empty System | Light, 1440 × 900 | The Design command bar identifies System Assembly. The main prompt still uses a floating card. |
| New Component | Light, 1440 × 900 | The default name **Component 1**, rename, scope, Cancel design and Finish Component occupy one row. The empty-state card repeats a Sketch action available in the toolbar. |
| Empty Sketch | Light, 1440 × 900 | A blank grid and dedicated drawing tools appear inside the Component draft. The palette shows XY and the offset in mm. This build opened directly on XY. |
| Dimension editing | Light, 1024 × 640 | The selected edge reads **76 mm** on the canvas and in the palette. The Horizontal constraint and Finish Sketch remain reachable. This build opened the palette for editing. |
| System Assembly | Dark, 1440 × 900 | The scope, active definition, Design Target selector and actions share one row. An installed bracket is visible under the contextual assembly tools. |
| Component Design and Timeline | Dark, 1280 × 800 | The active definition, occurrence breadcrumb and Done share a row. The Timeline distinguishes the bracket's **Base extrusion** from its saved Sketch. |

Compact Sketch in Light with a 76 mm edge and horizontal constraint

With a clean Studio profile, the status bar and Sketch Palette both use millimetres.
Editing the bracket from 75 to 76 mm, finishing the Sketch and saving retained both axis constraints and the extrusion's reference to the same Sketch and profile.
The right-angle bracket's definition opened from an assembly occurrence and from Design Target.
Done returned to the containing assembly.
Cancel Sketch and Cancel design returned the empty System to zero occurrences.

### Visual Sketch plane selection

These captures show the next native macOS build from `fd567afd` at 100% interface scale.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Origin plane selection | Light, 1024 × 640 | Distinct XY, XZ and YZ hit regions, keyboard-accessible plane buttons and Cancel. Drawing tools and the Sketch Palette appear after the selection. |
| Curved surface rejected | Dark, 1280 × 800 | The viewport remains in face selection and the command row describes where to click next. Origin planes and Cancel stay available. |
| Sketch on the bracket's top face | Dark, 1280 × 800 | The grid faces the selected surface, and the palette shows the component-local plane origin at Z = 18 mm. The circle is drawn in the new Sketch. |

Clicking the YZ patch in the viewport created a rectangle on YZ, and reopening went directly to the saved plane.
The CAD worker rejected the sphere and then accepted the bracket's planar top face in the same picker.
The saved XML contains the independent circle at Z = 18 mm and preserves the existing extrusion.
Cancel left the subsequent face picker without adding a Sketch.

### Editing Sketch dimensions in the viewport

These captures show the native macOS build from `60084f81` at 100% interface scale.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Invalid line length | Dark, 1440 × 900 | The selected edge stays visible, the editor asks for a positive length, and the palette still shows the applied 75 mm and Horizontal constraint. |
| Two-hole bracket width | Light, 1024 × 640 | The width editor stays inside the viewport above both cutouts. The height annotation stays visible and Finish Sketch waits for the current entry. |
| Arc radius | Dark, 1280 × 800 | The editor sits above the selected arc. The palette reports the previous 20 mm radius and fixed endpoints while 25 mm is pending. |

The horizontal edge accepted `7.8 cm` as 78 mm, preserved its constraints and rebuilt the original extrusion.
Undo and Redo moved the source between the two lengths as one authoring action.
The revised rectangular bracket saved at 65 × 42 mm with its two original cutouts, and the independent circle saved at 28 mm diameter.
The rounded bracket saved at 25 mm radius with both original arc endpoints.

### Extrude, Revolve and Fillet on the same bracket

The native macOS review used an 8 mm bracket plate with a named Sketch, one rectangle and one 12 mm circle.
Each image shows the same native Studio build from `209aec04` at 100% interface scale, with the CAD worker rebuilt from the same revision.
The Dark and Light windows share the same source fixture, with the Cut and Fillet saved in order.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Extrude New Solid | Dark, 1440 × 900 | The 12 mm cylinder is blue during preview and the plate stays fully in view. **Operation** sits beside the profile and depth in the same panel. |
| Extrude Cut | Dark, 1280 × 800 | Changing **Operation** keeps the circle and depth. **Bracket plate** is the target and the preview shows the through hole before the **Cut** action. |
| Fillet | Light, 1024 × 640 | The 2 mm rounded outer edge and the hole remain visible. The exact preview, one selected edge, radius and **Add Fillet** fit together. |
| Saved feature Timeline | Light, 1024 × 640 | **Base extrusion**, **Extrude Cut** and **Fillet** are visible together. **Select only** leaves the selected body unobstructed. |
| Revolve Cut | Light, 1024 × 640 | The same profile and target controls fit alongside axis, angle and offset. The 8 mm offset produces a visible notch along the far edge. |

A through cut in dark mode with the target and the current operation shown in the Extrude panel

The same Extrude task produced valid previews for all four operations.
Undo removed the Cut in one action, Redo restored it, and reopening the saved source retained the feature.
A direct viewport click picked the Fillet edge before the exact preview and save.
Revolve Cut also applied to the same target and appended a distinct feature to the Timeline.
The compact Light view exposed a gizmo over the new hole, so Select now starts active and Transform objects reveals the handles on demand.

#### Questions for Design Workflow Review

- With the feature commands in the toolbar, is the **Operation** choice prominent enough for someone doing their first Cut?
- Is it clear which body will change before committing in the compact Revolve capture?
- Do the saved Timeline chips give enough context to find the source Sketch and distinguish that action from editing the feature?
- Can the compact layout reclaim more viewport height while keeping the modelling tools and the task's primary action easy to reach?

The captures can be reviewed alongside the remaining priorities in [Implementation](IMPLEMENTATION.md#december-1-refinement-priorities).

### Compact Sketch Editing and geometric constraints

These captures show the native macOS build from `a035e2c0` at 100% interface scale.
The example starts with two open paths for a mounting plate, with one gap where their free endpoints should meet.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Coincident with both panels collapsed | Dark, 1280 × 800 | The first endpoint stays marked and the command row asks for the endpoint to keep. Each panel can be shown separately. |
| Saved plate Sketch | Light, 1024 × 640 | One contextual toolbar and Finish Sketch leave room for the H and V annotations. The Browser reports one profile, and the 52 mm field, coordinates and segment tools are separate. |
| Constraints menu | Light, 1024 × 640 | Horizontal, Vertical and Coincident have separate symbols. The current Vertical action is inactive, and Remove Axis Constraint is available for that line. |
| Pending dimension after clicking outside | Light, 1024 × 640 | The 0 mm entry and validation remain visible. The previous 52 mm and vertical relation remain in the palette until the entry is applied or cancelled. |

A 52 mm constrained Sketch with the compact toolbar and separate side panels

The native review clicked the loose endpoint and the fixed endpoint directly, and the Browser changed from two paths to one profile before Finish Sketch.
Horizontal and Vertical saved to the contour, and Extrude created a linked 12 mm Solid from that profile.
The left edge changed from 50 to 52 mm through the viewport editor.
The exact Solid rebuilt and reopened from the same Sketch and profile with both constraints intact.

This covers the Sketch layout and panel controls from UI-02, UI-03 and VP-02, with progress on CAD-04, CAD-05 and CAD-08. [Implementation](IMPLEMENTATION.md#consolidated-design-review)

### Design navigation and empty definitions

These captures show the native macOS build from `6bd02683` at 100% interface scale.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Empty System | Dark, 1440 × 900 | The Assembly Browser starts with its empty Components group collapsed. Design a Component and Add Existing Component sit directly on the viewport. |
| New Component draft | Dark, 1280 × 800 | Editing Component 1, the containing System, Cancel design and Finish Component share one row. The compact Create Sketch prompt opens the plane picker. |
| Installed Component navigation | Light, 1024 × 640 | One control shows the assembly, the occurrence label and the definition name. Back to Bench robot preserves the assembly view and selection, while Project definitions opens the Component on its own. |

A single Design navigation menu above the installed Component and the Component Browser

The native review entered an installed bracket from the Assembly Browser, returned to the same selection, and switched between the System and the standalone Component using keyboard navigation in the menu.
The empty System created a Component draft with its default name, and Create Sketch reached the plane picker.
Cancelling the picker and Component draft returned to the empty assembly.
The compact menu and empty prompts address UI-01 and UI-04 through UI-07 in the [consolidated review plan](IMPLEMENTATION.md#consolidated-design-review).

### Automatic closed profiles and cutouts

These captures show the native macOS build from `5890b37e` at 100% interface scale.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Automatic profile | Light, 1440 × 900 | Snapping the final segment to both endpoints returns to Select. The Palette confirms the closure and the Browser reports one profile. The highlighted exterior segment is the next opportunity for CAD-03. |
| Second inferred cutout | Light, 1440 × 900 | The new cutout is blue, its diameter is editable directly in the Palette, and the older cutout and exterior remain neutral. |
| Extrude preview | Light, 1280 × 800 | The exact preview shows two through holes. The Parameters panel identifies the source profile and reports two cutouts. Save and Create Solid both look primary, which is tracked with consistent preview panels under MECH-05. |
| Reopened Component | Dark, 1024 × 640 | The Browser, saved base extrusion and both through holes are visible together at minimum size. The viewport toolbar fits on one line after resizing settles. |

The two automatically recognized cutouts in the exact extrusion preview

The initial capture showed two separate open paths after snapping the fourth side of the outline and finishing the path.
That flow required another manual profile action even though the endpoints met.
In the first cutout capture, the exterior still showed a blue segment and its length, which drew attention away from the newly created hole.
The final capture highlights the new cutout in blue, hides the unrelated canvas dimension and orders the cutout fields before the exterior fields.
The native workflow changed the second diameter to 10 mm, extruded the profile to 12 mm, saved the Component and reopened it.
The saved source contains one four-sided profile, two circular cutouts and an Extrude referencing the same profile.

### Shared outline recognition and cutout admission

The native macOS review used the same saved open paths as the revision-checked CLI review, at 100% interface scale.
Each capture includes the full Studio window.

| Workflow state | Content size | Full-window observation |
| --- | --- | --- |
| Open outline in the path checklist | 1440 × 900 | The selected base turns blue, Create Profile stays disabled, and the hint explains how to select the remaining paths or return to drawing. |
| Nested profile before applying a cutout | 1280 × 800 | The inner profile is blue, its 25 × 20 mm dimensions stay legible, and Use as Cutout explains the available placement. The spare path and its 25 mm dimension stay neutral. |
| Cutout selected with Finish Sketch available | 1024 × 640 | The selected cutout and its dimensions are blue. The outer contour and the spare path are visible together, and the Palette keeps the cutout selector in view. |

The first pass exposed a hint that proposed drawing while the checklist had focus, a blue dimension on the unselected spare path, and a compact Palette that scrolled past the cutout selector.
The revised hint names Cancel, the active geometry owns the accent color, and scroll reveal targets the cutout controls.
Adding a circle manually still reveals its center and diameter fields in the compact Palette.
Studio finished and saved a profile with one cutout and the unrelated path still present.
The CLI produced identical exterior and cutout geometry from the same input paths, including the authored `span` expression.
An incomplete outline was rejected and left the saved Component byte-for-byte unchanged.
All 54 focused checks passed across the geometry library, Studio Sketch editing and the CLI, including the native Open Cascade checks.
Studio closed after the review.

### Geometry selection and contextual properties

The three requested geometry selection captures use native macOS build `4d0bfebe` at 100% interface scale.
The point, dependency and compact-window captures come from the preceding verification builds of the same change.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| First internal circle | Light, 1440 × 900 | One ring turns blue. The Palette shows the hole's center and diameter. |
| Both internal circles | Light, 1440 × 900 | Cmd-click adds the second ring. The Palette shows the group count and one removal action. |
| Exterior edge | Light, 1440 × 900 | A plain click replaces the two rings with the bottom edge. The Palette shows the 90 mm line and its constraint. |
| Contour vertex | Light, 1440 × 900 | The selected point is distinct from its adjacent segments. The Palette leads with its X and Y coordinates. |
| Protected selection | Light, 1280 × 800 | The profile and independent line both remain selected. The Palette explains why the profile blocks removal of the group. |
| Palette hidden | Dark, 1024 × 640 | Two curves stay highlighted and the Sketch header carries the same count while the canvas expands. |
| Moved contour vertex | Dark, 1024 × 640 | The point moved from −45, 25 mm to −40.1, 21.2 mm. The drag hint appears beside the point and the Palette shows its updated coordinates. |

Two internal circles selected together in the Sketch viewport

The baseline capture highlighted an exterior edge before the engineer chose anything.
Clicking the interior cleared that default selection, and a modified click replaced the first curve.
The new Sketch starts with an empty selection and accepts clicks in profile material.
In the first vertex capture, the Palette showed an adjacent line length before the point coordinates.
The revised Palette puts the point coordinates first and shows the two internal circles without exterior fields.
The first exterior-edge capture still listed the cutout fields, so the final capture shows only the selected exterior geometry.
In the first drag capture, the hint appeared at the top of the viewport.
The final drag capture places it beside the point.
The linked Solid remains visible as a reference during the edit.
Its opacity and separation from the Sketch remain part of VP-05.

The native workflow removed an independent line and arc together, finished the Sketch, rebuilt the linked Solid and restored both curves with one Undo.
Escape cleared the group at minimum size without leaving the Sketch.
Studio closed after the source fixture was restored.

### Exact dimensions during drawing

These macOS captures use the drawing implementation in `ab7952ab` at 100% interface scale.
The images precede the final cleanup of input between consecutive drawing steps, which was checked separately at minimum size.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Rectangle preview | Light, 1440 × 900 | Width 100 mm and height 60 mm control the blue outline while the Browser still reports an empty Sketch. |
| Placed rectangle | Light, 1440 × 900 | Enter placed one rectangle and returned to Select. The Palette retains both dimensions and Finish Sketch is available. |
| Reopened Sketch | Dark, 1280 × 800 | The saved rectangle still shows 100 mm and 60 mm when selected. |
| Arc preview | Dark, 1024 × 640 | The through point and starting vertex are visible. End X and End Y fit beside the preview while Place Arc remains reachable. |

The 100 × 60 mm rectangle preview before placement

The original flow offered only a pointer click for the opposite corner.
The first numeric preview clipped the height readout beside the Palette and kept plane settings in the drawing controls.
The revised preview keeps both readouts visible and the Palette shows the current drawing step.
Entering 0 mm kept the editor open with a range message and prevented placement.
The native workflow placed the rectangle with Enter, used Finish Sketch, saved the source and confirmed the same dimensions after reopening.
The saved source records a 100 × 60 mm rectangle, a 20 mm circular cutout, a 25 mm vertical line and an arc with the typed through and end coordinates.
The compact review confirmed Dimension reopens a hidden Palette and focuses the first input.
Placing a line clears its exact values before the next segment.
Studio closed after the review.

### Persistent Sketch dimensions

These macOS captures use `09116cef` at 100% interface scale.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Driving dimensions and measured geometry | Light, 1440 × 900 | The Palette shows no selection. Continuous blue lines annotate width, height and diameter, and dashed lines annotate the independent line and arc. |
| Dimensions hidden | Light, 1280 × 800 | Display lists Show Dimensions, and the same Sketch remains visible with only its geometry. |
| Rounded contour at minimum size | Dark, 1024 × 640 | Width and height sit outside the closed outline. A leader meets the arc for R 12 mm, and the blue diameter crosses the 9 mm cutout. |

Driving dimensions and measured geometry visible with no Sketch selection

The original Sketch lost all labels after a click on empty canvas.
The first compact capture also lost the radius when the leader pointed beyond the right edge.
The final layout tries different points along the same arc and places linear dimensions outside the contour when space permits.
The native workflow changed a cutout diameter from 20 to 24 mm and a contour radius to 12 mm from the canvas.
Both values were saved and verified after reopening.
An invalid diameter remained in the editor after a click on empty canvas.
Dimension opened the editor for a selected profile even with Show Dimensions disabled.
Studio closed after the review.

### Equal diameters on a two-hole bracket

These macOS captures use `6754df11` at 100% interface scale.
The same 100 × 60 mm bracket and its linked extrusion were used for each state.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Constraints with two selected holes | Light, 1440 × 900 | The 18 mm and 12 mm diameters are still independent. Equal has a distinct glyph and the Palette says which diameter will be used. |
| Two holes at 18 mm | Light, 1440 × 900 | Applying Equal gives each boundary an equals marker. The Palette explains that either diameter can drive both. |
| Overlapping holes | Light, 1280 × 800 | Both holes show the attempted 55 mm diameter. The Palette and status bar report the conflict, Finish Sketch is disabled, and either diameter remains editable. |
| Both holes at 22 mm from one edit | Light, 1280 × 800 | The conflict clears, Finish Sketch is available, both markers remain, and each leader reads 22 mm. |
| Rebuilt extrusion | Light, 1280 × 800 | The bracket shows two clean through holes and retains the original Base extrusion in the Timeline. |
| Saved Sketch reopened | Dark, 1024 × 640 | Both 22 mm labels and both equals markers remain with no selection. The height label sits clear of the left circle even with both panels open. |

One diameter edit updates both holes on the bracket

The first native pass showed the old cutouts of the committed extrusion under the new outlines.
The final Sketch view hides its linked Solid during editing so the canvas shows one boundary per hole, then restores the rebuilt Solid when the Sketch finishes.
The first compact capture also put the height label over the left circle.
Linear annotations now try alternate positions along their line to keep labels clear of circular boundaries.
Removing Equal in the reopened Sketch preserved both 22 mm diameters, and cancelling that test preserved the saved relationship.
The saved XML and `cad inspect` both identify the original profile and its two cutouts.
Studio closed after the review.

### Parallel, Perpendicular and Equal for straight segments

These macOS captures use `57b42246` at 100% interface scale.
The same Sketch has three open paths and a construction line.
The main path drives the parallel and perpendicular orientations of the other paths and the length of the construction line.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Three relationships at 50 mm | Light, 1440 × 900 | All markers remain visible with no selection. Parallel, perpendicular and equal-length symbols sit clear of their dimension labels. |
| Second relationship rejected | Light, 1440 × 900 | The Palette shows the existing Equal Length and explains why its endpoint cannot take another driver. The existing geometry and Finish Sketch stay available. |
| Reference length changed to 55 mm | Light, 1280 × 800 | The construction line follows to 55 mm, the two angular lengths are unchanged, and the previous message has cleared. |
| Saved Sketch reopened | Dark, 1024 × 640 | Both 55 mm labels and all three relationship types fit with the Browser and Palette open. The construction line uses a dashed measured annotation. |
| Reference endpoint moved | Dark, 1024 × 640 | Changing the endpoint to Y = 36 mm rotates both angular followers without changing their lengths. The reference and guide both show 62.834 mm. |
| Guide freed and reopened | Dark, 1440 × 900 | The guide remains 55 mm and has a solid driving annotation. The other two relationships remain visible. |

Parallel, perpendicular and equal-length relationships in the compact Sketch after reopening

The first native pass crowded the reference dimension with stacked symbols and showed unrelated relationship controls for a selected pair.
The final layout places symbols on the clear side of the line and shows the selected pair's relationship in a compact Palette row.
A rejected command now reports its reason beside the current relationship and clears after a successful edit.
The unlink check used a source guide authored at 21 mm and evaluated at 55 mm.
Removing Equal, saving and reopening confirmed that Studio keeps the visible length and makes it independently editable.
The saved XML confirms parallel direction, a right angle and 55 mm equal lengths, and `cad inspect` lists the three relationships.
Studio closed after the review.

### Feature Task Panels and a two-Solid Cut

These macOS captures use `4b4b6861` at 100% interface scale.
The Component contains two adjacent Solids named Bracket and Spacer, and a circular Sketch named Clearance bore.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Choose the Cut target | Dark, 1440 × 900 | Target Solid lists Bracket and Spacer. The viewport frames both and the footer offers Cancel and Cut. Cut becomes available after choosing a target. |
| Exact Cut preview | Dark, 1280 × 800 | The preview shows the through hole in Bracket and keeps Spacer in view. The Task Panel identifies the target and pins its actions at the bottom. |
| Applied Cut in the Timeline | Dark, 1280 × 800 | Bracket has a Cut entry after its base extrusion. The ordinary CAD controls and project actions return when the task closes. |
| Pick a Fillet edge | Light, 1024 × 640 | The picked Spacer edge is blue. The Task Panel lists one edge and Preview Fillet is enabled with both Solids visible. |
| Exact Fillet preview | Light, 1024 × 640 | Spacer shows the 2 mm rounded edge. Add Fillet occupies the same footer position as Cut. |
| Revolve axis crossing the profile | Light, 1024 × 640 | The dashed axis and inline message point to the invalid offset. Create Solid is disabled and Cancel remains reachable in the fixed footer. |

Exact Cut preview with Bracket and Spacer both visible

The original Extrude put its confirmation at the top next to Save and Try, while Fillet put confirmation inside the Inspector.
Both now use the same side panel, with the parameters scrolling independently of the footer.
The first compact Fillet pass reserved space for a second Inspector and hid the viewport.
The final layout retains the viewport and pickable geometry at 1024 × 640.
The first Cut preview framed Bracket too tightly to compare it with Spacer.
The preview now frames the adjacent Solids together and the source picker shows the semantic Sketch and profile names once each.
The saved source contains one new Cut on Bracket, preserves its base feature and preserves the entire Spacer definition.
Cancelling the Fillet preview restored the saved geometry.
Changing the Revolve axis offset to -24 mm cleared the error and enabled Create Solid, and cancelling left the source intact.
Studio closed after the review.

### A nested circle on an already-extruded plate

These macOS captures use `d6666891` at 100% interface scale.
The comparison uses a 100 × 60 mm rectangle before it drives a feature and an equivalent plate that already drives an 8 mm base extrusion.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Automatic cutout on the unused plate | Light, 1024 × 640 | The Browser shows one profile. The Palette identifies the circle as a cutout and offers Make Separate Profile. The circle and its dimension fit with both panels open. |
| Separate profile on the extruded plate | Light, 1440 × 900 | Clicking inside the 22 mm circle fills its selected region and leaves the outer edge neutral. The Browser shows two profiles, and the Palette explains the existing feature and the alternatives. |
| Explicit conversion to a cutout | Light, 1440 × 900 | The existing plate becomes one profile with a cutout. The Palette keeps the 22 mm diameter and explains how separating the cutout affects the linked feature. |
| Extrude Cut from the inner profile | Light, 1280 × 800 window | Clicking the inner region in Extrude selects the circle. The Task Panel lists Cut and Bracket, and the exact preview shows a through hole. |
| Saved Cut and base extrusion | Light, 1280 × 800 window | The original base extrusion appears before Extrude Cut on Bracket. The selected Solid shows the resulting hole and the Browser still shows two Sketch profiles. |

The inner circle is directly selectable inside the profile that drives the existing extrusion

The Palette now explains why an already-used outer profile keeps a new inner boundary separate.
The narrow window keeps the cutout action near the selection and uses the viewport for a single cutout instead of repeating it in a Palette thumbnail.
During the sweep review the profile picker said to choose a saved profile even when the Sketch was already available in the session.
The final picker says **Choose a profile**.
The native workflow converted the 22 mm circle to a cutout, made it separate again, and picked that region directly for the subsequent Cut.
The saved source keeps the original base extrusion and its `plate` reference and adds one Cut linked to the independent circle.
The separate unlinked case saves the circle as a cutout under its only profile.
The 50 focused CAD and Sketch tests also passed, including crossing and coincident hits, ambiguous enclosure and exact conversion in both directions.
Studio closed after the review.

### Material, edge and axis cues in CAD previews

These macOS captures document the preview behavior in `e75a5cf2` at 100% interface scale.
The bearing captures use the final axis contrast pass.
The bracket fixture contains a second, adjacent Solid so each operation can be reviewed in context.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Standalone extrusion | Light, 1440 × 900 | The blue boss is a separate Solid. The full Bracket and Spacer remain in view, and Create Solid is available. |
| Join into Bracket | Light, 1440 × 900 | The same boss is teal, the original stock remains neutral, and the Added material legend identifies the cue. |
| Cut through Bracket | Light, 1280 × 800 | The translucent orange cue reveals the through bore and stays within the plate. Bracket is selected as Target Solid and Spacer stays neutral. |
| Fillet on a referenced edge | Light, 1048 × 655 | The blue guide identifies the original edge beside the rounded result. The edge legend, radius and confirmation remain visible. |
| Chamfer on the same edge | Light, 1024 × 640 | The 1 mm bevel keeps the same guide and legend. The Task Panel remains usable at the minimum window size. |
| Revolve axis crossing | Light, 1024 × 640 | A red dashed guide crosses the circular profile. The warning identifies Axis offset and Create Solid is disabled. |
| Exact Revolve preview | Light, 1024 × 640 | The longer, outlined axis remains readable through the blue bearing at −24 mm offset. Create Solid is enabled. |

Exact removed material highlighted only on the Cut target

The first standalone preview zoomed tightly onto the new boss and cropped the original Solids.
The opening frame now includes the local Solids, and Frame Preview can still focus the result.
The first Join pass showed the legend while the viewport discarded the temporary mesh.
The corrected cache keeps the cue for the lifetime of the task and releases it after cancellation or confirmation.
The first Revolve axis was too short and low-contrast in perspective.
The final guide extends beyond the profile, uses a light outline in the light theme, and labels the rotation axis.
The native kernel check measured 8 mm of removed volume along a 12 mm sweep through an 8 mm plate, and verified the selected Fillet and Chamfer segment endpoints.
The native walkthrough cancelled all seven preview states and confirmed the authored feature lists were unchanged.
All 85 focused Studio tests passed, including the exact material bounds and the edge treatment transaction.
Studio closed after the review.

### Editing a bracket in the installed assembly

These macOS captures document the in-context workflow in `b6b96bdb` at 100% interface scale.
The disposable Workshop Rover has a chassis deck, a two-hole motor bracket and the Library TT gearmotor mesh.
Two authored rigid attachments hold the bracket to the deck and the motor to the bracket.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Installed bracket in Component Design | Light, 1440 × 900 | The breadcrumb identifies Workshop Rover and Motor bracket. Frame Assembly Reference shows the full translucent deck and motor around the opaque bracket. The Component Browser lists only the bracket's editable geometry. |
| Mounting plate sketch in context | Light, 1280 × 800 | The motor is visible beneath the 88 × 42 mm profile and two bolt holes. The context toggle and Project Reference Line are available, and the long guide extends beyond the part. |
| References hidden in Sketch Editing | Light, 1056 × 660 | The inactive toggle distinguishes this view, and both holes and the construction guide remain available. Project Reference Line leaves the Palette when no reference geometry is visible. |
| Left hole edited to 7 mm | Light, 1024 × 640 | The motor and deck remain visible with the 7 mm and 6 mm driving dimensions. The height dimension line clears the left hole. Finish Sketch and both panel controls remain reachable. |
| Saved bracket rebuilt in place | Light, 1024 × 640 | The opaque bracket shows the two through holes, the base extrusion stays in the Timeline, and the background motor and deck keep their positions. |

Editing the mounting plate beside the installed motor and chassis references

The original Component Design view left the reference visibility setting in the View menu, and the Sketch Editing toolbar had no way to toggle it.
Both views now show the control directly, and Sketch Editing uses a softer reference material.
A 155 mm construction guide initially dominated the Sketch frame.
The opening frame now favors the profile and paths while keeping the guide in the document.
During the compact resize pass, the 42 mm dimension line crossed the left hole.
The final layout tries closer exterior offsets and checks the candidate line against circular geometry.
The saved source changes the left hole from 6 to 7 mm and retains the original base extrusion and guide.
The Project, System, motor and chassis files stayed byte-identical, including both authored attachment frames.
The fixture's two attachment reviews remain due and the CLI validates the saved Project source.
All 103 focused Studio tests passed, including the Sketch reference toggle and compact dimension layout regressions.
Studio closed after the review.

### CAD Timeline and source Sketch navigation

The native Light review used a 104 × 62 mm mounting bracket with a 12 mm extrusion, a separate 24 mm cut profile, and a suppressed 6 mm hole.
In the baseline, the Timeline showed technical IDs under the operation labels and used a small pause symbol for suppression.
Opening either linked Sketch required going through the Component Browser or feature Inspector.
The revised per-Solid strip uses the modeling toolbar's glyphs, puts each Sketch before its first linked feature, and spells out the suppressed state.
The first compact capture clipped the final state label, so the compact heading was shortened and the full window was reviewed again.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Ordered history | Light, 1440 × 900 | The strip reads Plate outline, Extrude, Motor clearance, Cut and Hole. Suppressed is legible below Hole. |
| Source Sketch | Light, 1280 × 800 | Selecting Motor clearance from a clean feature Inspector opens the correct Sketch. Its name, 24 mm dimension, linked-Solid feedback and exit actions are visible across the full window. |
| Suppressed operation | Light, 1024 × 640 | All five steps and the full suppression label fit beside the Solid name. The selected Hole opens the Inspector with its 6 mm diameter and Restore Feature action. |

Restore updated the Timeline and the Inspector immediately.
Undo returned both to Suppressed and restored the saved source state.
Canceling Sketch editing returned to the Timeline without a source change.
The Studio review instance was closed.

### Bundled SDK and Scenario results

Studio was built from the pinned Phoxal SDK workspace at `1.0.0-alpha.1` after the monorepo SDK sources were removed.
With offline Cargo resolution and no SDK override, the macOS bundle prepared and ran the Scenario Basics Rust program in a fresh build cache.
The test verified that the cube reached the expected height, contacted the ground and settled within the velocity tolerance.
The packaged CLI and the independent Git consumer reported the same SDK fingerprint.
A sealed Button Indicator release bundled `Cargo.toml` and `macros/Cargo.toml` under `.phoxal-release-sdk`.
An extracted copy passed all three Button Indicator checks offline in a receiving app with its own SDK resource removed.

The initial review showed **Scenario Basics** in the application header and repeated **Scenario basics** in the setup and capture rows.
Studio now compares those names without regard to case when deciding whether to show the role alone.
The target menu still lists the full Scenario name.

| Full Studio window | Observation |
| --- | --- |
| Preparing the Rust test program | The cube and its context remain visible while the bundle prepares the program. The capture row reads Scenario test, and Cancel preparation is available. |
| Completed test with three passing checks | The cube, read-only capture status and three measurement results are visible together at 1280 × 800. Return to setup stays at the start of the context row. |

The Studio review instance closed after verification.

### Design Inspector selection framing

In System Assembly, selecting Component 1 in the Browser opened its Inspector over the plate's rounded edge at 1280 × 800.
Studio now checks the actual panel bounds and adjusts the view when a layout change would cover the selected geometry.
The fix retains the viewing angle and can zoom out to fit a larger selection.
The offscreen Component review verified that selecting already clear geometry preserves the view, that panning is available with the Inspector open, and that reopening the Inspector recovers an obscured selection at the same zoom when there is room.

| Full Studio window | Observation |
| --- | --- |
| Plate before the fix | The Inspector covers the right edge, so the engineer cannot see the full outline and the property controls together. |
| Plate after the fix | The full outline and fillet fit between the Browser and Inspector at 1280 × 800. The Component name and primary action stay visible. |
| Robot V1 at the compact minimum | The selected chassis stays visible with the Browser and Inspector open. The panels scroll independently and the Inspector footer remains reachable. |

The native Dark review also checked the plate at 1440 × 900 and at the compact minimum.
The saved plate source matched the original checksum and both Studio review instances closed.

### CAD history framing and recovery

The original CAD Features Inspector opened in a wide docked column.
At 1280 × 800, the resulting viewport put the end of the plate under the Component Browser.
CAD Features now uses the anchored Inspector and refits the selected Solid if opening the history or narrowing the window would obscure it.
Short histories use one scrolling region when needed, and the action row stays visible with longer fields and messages.

| Full Studio window | Observation |
| --- | --- |
| Fillet at 1440 × 900 | The plate, 2 mm radius and selected base edge fit together. Back, Suppress and Remove sit on one row. |
| Fillet at 1280 × 800 | The entire plate fits between the Browser and Inspector at the width that previously obscured it. |
| Cut at the compact minimum | Clicking Cut in the Timeline reopens the hidden Inspector at the linked Sketch and exposes Edit Sweep and Edit Sketch. |
| Rejected Fillet at the compact minimum | The 100 mm radius draft is rejected. Rebuild failed, the last valid plate and Cancel stay visible. |

Cancelling the rejected draft left the saved Component XML byte for byte unchanged.
The Studio review instance closed after verification.

### Downstream CAD feature failure

The review opened a notched plate whose 1 mm Cut left the opposite upper edge available to its 2 mm Fillet.
Changing the Cut depth to 8 mm split that upper edge into two candidates and made the Fillet's saved reference ambiguous.
The worker reported the Fillet's feature ID.
Studio kept the Cut draft selected, marked the downstream Fillet in the Timeline and Inspector, and showed the last valid plate throughout.
Clicking the marked Fillet opened its edge reference and retained the unapplied Cut dimension.
The detailed diagnostic remained available under **Rebuild details**.

| Full Studio window | Observation |
| --- | --- |
| Downstream failure at 1280 × 800 | The Cut is labelled Draft and the Fillet carries the rebuild failure. The status, geometry and Cancel are visible together. |
| Failed feature at the compact minimum | Clicking the Fillet in the Timeline opens its radius and selected-edge details. The Cut remains an unapplied draft. |

Cancelling cleared the failure marker and left the saved Component XML byte for byte unchanged.
The Studio review instance closed after verification.

### Pattern rebuild recovery

On Apple silicon, the Rover deck review changed a saved linear Pattern from 35 mm to 55 mm between four bores.
The fourth bore fell outside the Solid.
In the original Inspector, the failed position appeared only after opening **Rebuild details**.
The last valid plate and the draft stayed visible.
The Inspector now shows the failed position and reason directly below **Pattern spacing**, and keeps the full worker diagnostic in **Rebuild details**.
The first inline message wrapped its last word at compact width, so the worker wording now fits on one line in the Inspector.

At 1281 × 802, the full plate, failed Timeline feature, drafted dimension, diagnostic and footer fit together with the details disclosure visible.
At 1025 × 672, the Inspector keeps the same essentials visible and the details remain reachable by scrolling.

[Desktop window showing the failed Pattern](images/design-review-2026-12-03-pattern-recovery/desktop.jpg)

![Compact Studio window showing the rejected 55 mm Pattern spacing alongside the last valid plate](images/design-review-2026-12-03-pattern-recovery/compact.jpg)

The saved Component matched its original bytes after rejection.
Changing the draft to 40 mm rebuilt the Pattern and cleared its failure marker.
Reopening Studio restored the saved spacing, and cancelling a second rejected draft preserved 40 mm.
The review instance closed and the CLI exported exact STEP from the saved Component.
The focused checks cover the inline diagnostic at 1024 × 640, cancellation, downstream feature attribution and Pattern rebuilds from the CLI.

### STEP plate with linked Cut and Fillet

The macOS review imported a 90 × 44 × 8 mm STEP plate into a disposable Component and created a circular Sketch on its upper face.
The first attempt could only extrude outward and returned a generic preview error.
Extrude and Edit Extrusion now offer **Flip direction**, show which side of the Sketch plane is active, and explain how to recover when the Cut misses the stock.
The face picker now frames the part when it opens and offers **Frame geometry**.
Finishing a linked Sketch restores the prior model view after rebuilding.

| Full Studio window | Observation |
| --- | --- |
| Planar face picker | At the compact minimum, the full face and rounded edge fit in the viewport. The face prompt, framing action and Cancel remain visible together. |
| Outward Cut | The last valid plate remains visible. The error appears beside the depth and direction controls, and Apply stays disabled. |
| Recovered preview | Reversing the direction and entering a 10 mm magnitude restores the exact preview. The bore, rounded edge and primary action fit in the window. |
| Linked diameter edit | The selected circle has a 16 mm diameter in the viewport and Palette. The Palette explains that the linked Solid rebuilds on Finish Sketch. |
| Rebuilt part and Timeline | The prior model view returns with the whole rebuilt part visible. The Timeline retains STEP, Sketch 1, Cut and Fillet. |

The native workflow applied an inward 12 mm Cut and a 2 mm Fillet on the upper end edge.
It reopened the source Sketch from the Timeline, set a 14 mm diameter, saved the regenerated result and exported exact STEP from the Solid Inspector.
CadQuery OCP independently reopened one valid closed Solid with 90 × 44 × 8 mm extents, a 7 mm bore radius, a 2 mm fillet radius and a volume of 30,410.726 mm³.
The corresponding CLI 3MF export had the same extents, one closed oriented mesh and one through-opening.
The package-owned stock STEP matched the original byte for byte.
A second native edit from 14 to 16 mm exercised the restored viewport framing.
The outward edit of the already-saved Cut kept the saved model visible, and the recovered inward preview was cancelled afterward.
The Studio review instance closed after verification.
Measuring a physical print remains open.

### STEP motor, plane alignment and named Mounts

The native macOS review used the Library's TT gearmotor and a disposable Workshop Rover Project with a chassis and two occurrences of the same bracket.
Studio kept the supplier STEP as one rigid Solid containing all 16 closed bodies.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Supplier STEP placement | Light, 1440 × 900 | The task identifies the import as a rigid STEP assembly. The translucent preview keeps the casing, shaft ends and mounting lugs visible. |
| Mount on the imported Solid | Light, 1440 × 900 | The Component Browser identifies Gearbox flank and its axis marker sits on the opaque casing. |
| Two brackets aligned to one plane | Light, 1024 × 640 | Both brackets are selected. The fixed chassis witness and both moving points remain visible. The 8 mm offset gives the left bracket a −27 mm translation and the right bracket a −37 mm translation. Apply Alignment stays in the footer. |
| Named Mount match before applying | Light, 1024 × 640 | The docked panel displays both names, the green confirmation and Place and attach together. The viewport frames the motor and bracket around the Mount marker. |
| Saved assembly reopened | Light, 1280 × 800 | The selected rigid attachment identifies Motor seat and Gearbox flank. The opaque motor and highlighted bracket show the installed relationship. |

Reviewing the motor and bracket through their named Mounts in the compact viewport

The original placement panel floated over the viewport and put both Mount selectors below the manual pose fields.
The docked panel now exposes Connect using Mounts before the pose fields, with dedicated controls for each placement method.
Review Mount Alignment frames the two Solids and removes manual transform handles from the matching view.
Save, Try and Create Scenario leave the header during import placement, Component placement and the plane alignment review.
The reopened attachment shows applied settings and a Done action until the user edits its fields.
The geometry warning appears only when the saved endpoint geometry needs review.

In Studio, one Apply Alignment moved both brackets while the System still had zero connections.
The saved chassis pose stayed unchanged.
A grouped CLI edit attached both brackets at their aligned poses.
Back in Studio, one Place and attach added the motor occurrence and its connection between the two named Mounts.
Undo removed both together, and Redo restored both.
The saved supplier file matched the original byte for byte.
The exact CAD fit report found contact at all three saved attachments, with zero gaps, zero interference and zero unavailable pairs.
All 99 focused Studio checks and both CAD CLI regressions passed with the native STEP worker.
Studio closed after the review.

### Develop software composition and authored Host wiring

The native macOS review used a disposable copy of Differential Drive for Software and the saved GPIO LED bench for Hardware.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Software Graph and Motion Inspector | Light, 1440 × 900 | Motion drives the two wheel nodes, and both Encoder routes lead to Odometry. All three operating settings fit together, including the 460 mm track width and 70 mm wheel radius. |
| Selected route in the Software Table | Light, 1280 × 800 | All four routes show Passed. The left velocity connection is selected, and the Inspector repeats the Table's endpoint names and identifies their Command directions. |
| Geometry-linked setting editor | Light, 1024 × 640 | Both named wheel Solids, the resolved measurement and the form actions remain visible. The graph fits beside the Inspector, with the Development Browser accessible from the Composition header. |
| Authored Host and physical wiring | Light, 1280 × 800 | The System Host shows the Raspberry Pi target. The GPIO requirement, cable and Component interfaces are visible. A short note directs the reader to Test for a live connection. |

Develop at compact width with the complete graph and a geometry-linked setting open

The original setting rows spread across the Inspector and truncated their resolved values.
The final rows align the field names and actions, show their values and distinguish design sources by the named Solids.
The compact layout keeps the Browser available from the header and fits the graph when the view changes size until the user pans or zooms.
Table and Inspector use the same endpoint labels, with stable source addresses available on hover.

Studio validated all four Software routes and retained the selected left velocity connection when switching between Table, Graph and Hardware.
Invalid JSON left the setting draft visible and disabled Apply.
A valid wheel-speed setting exposed Save in Develop and wrote the value to the disposable source.
Undo and Save restored the original source.
Open Code opened the Motion package's Cargo workspace in RustRover Safe Mode.
In Hardware, Edit cable showed the saved `computer.gpio` and `indicator.signal` endpoints, and Cancel left the saved wiring unchanged.
This capture qualifies the authored wiring and configured target.
Live Host execution is tracked under Hardware Test.
All 54 focused checks passed, including the two Linux target compilation checks.
Studio closed after the review.

### Controller public mappings follow-up

This focused review covers DEV-04 and compact label improvements from the follow-up Design Workflow Review.
The full native Studio windows show a disposable Differential Drive System at 100% interface scale.

| Workflow state | Content size | Full-window observation |
| --- | --- | --- |
| Command mapping to Motion | 1440 × 900 | The selected dashed `drive` path ends at the Motion input, and the Inspector highlights the same port and its `motion.drive` target. A legend distinguishes the public paths, and the four solid internal routes remain visible. |
| State mapping from Odometry | 1280 × 800 | The highlighted dashed path reaches `odometry.estimate`. A second State path reaches the left Encoder. At this zoom, the graph uses one line per port and keeps the full endpoint paths in the Inspector. |
| Encoder mapping selected from Inspector | 1024 × 640 | The selected `left_encoder` row and dashed path agree. The Controller ports remain readable beside the Inspector, and the full `left.encoder.state` endpoint remains visible. Long wheel labels can still truncate in the graph and can be inspected on hover. |

The baseline left the Controller disconnected visually even though Rust validation passed.
The first mapped capture overlapped the departure paths, and the compact preview showed tiny port names and contract captions competing for space.
The revised routing separates the departure paths and highlights a single selected mapping, and the compact view keeps port names at a readable size while moving contract captions out of the node body at reduced zoom.
Studio showed all three mappings before and after validation, and all four internal connections remained Passed in the Table.
Selecting a mapping from either the Graph or Inspector left the authored System byte-for-byte unchanged.
Studio closed after the review.

### Develop payload contracts

This native macOS review covers DEV-06 and compact port legibility on a disposable Differential Drive System at 100% interface scale.
The baseline showed the same generic Record label for the Odometry estimate and both encoder inputs, and the Ports section appeared below five operating settings.
The final Inspector puts Ports first and expands Rust payload fields in place.
The first Table capture used raw paths for Behavior endpoints and names for Drivers.
The final Table and connection Inspector use the same named endpoints, with exact source addresses available on hover.
The first compact capture clipped the two wheel port names.
The final graph shows the unique final segments `velocity` and `state` at 64% zoom and retains the full addresses on hover and in the Inspector.

| Workflow state | Content size | Full-window observation |
| --- | --- | --- |
| Odometry ports after Validate | 1440 × 900 | The selected node keeps its routes highlighted and its Inspector shows all six Odometry fields with their exact types and declared units. |
| Motion connection in the Table | 1280 × 800 | All four routes are visible with their named payloads. The selected Motion output and left wheel input agree with the Inspector, which expands `SetVelocity` to show `velocity` in rad/s. |
| Public encoder mapping at minimum width | 1024 × 640 | The selected dashed mapping and exact `left.encoder.state` endpoint remain visible beside `EncoderState` in rad and rad/s. The wheel nodes show complete short labels without ellipses. |

The native validation passed and opening the disclosures left the source unchanged.
The saved Robot V1 System reported the matching EncoderState, Odometry, ObstacleState, RGB and depth payload names through `system ports` in a disposable Project.
All 20 focused Studio checks passed, including the two Linux-target compilation checks, and all 46 SDK tests passed.
Studio closed after the review.

### Design-linked setting geometry

This native macOS review covers DEV-08 on a disposable Differential Drive System at 100% interface scale.
The baseline Track width editor showed two named dropdowns and the resolved distance without a way to identify either wheel in the model.
The first viewport review left the blue chassis competing with the selected wheels and showed the pick instruction twice after a rejected click.
The revised Design view mutes surrounding geometry, labels the referenced Solids with leaders, and uses one recovery message when a pick is rejected.
At minimum width the first returned draft clipped Apply and Cancel below the Inspector.
The revised Inspector focuses on the active setting during editing and keeps Apply and Cancel visible.

| Workflow state | Content size | Full-window observation |
| --- | --- | --- |
| Reveal Track width in Design | 1440 × 900 | Both wheel Solids are framed and clearly named. The assembly and camera orientation controls stay visible, and Back to setting returns to Motion. |
| Rejected wheel-radius pick | 1280 × 800 | Clicking the electronics enclosure keeps the task active. The two eligible cylinders stand out in blue and the warning directs the engineer to them. |
| Wheel-radius draft after picking | 1024 × 640 | Develop restores the same Motion Inspector with the right wheel reference and its resolved 70 mm radius. Apply, Cancel and the named dropdown all fit. |

Escape returned from a rejected pick and preserved the original left wheel in the draft.
Picking the right wheel preserved the authored System until Apply, which created one undoable edit.
Undo restored the original left wheel reference and the source on disk matched the original fixture byte for byte.
All 17 focused Develop checks passed, including the viewport selection and Undo regression.
Studio closed after the review.

### Typed operating settings

The design review and the architecture review asked for ordinary authoring from the Rust settings declaration.
The native review used a disposable Differential Drive System on macOS at 100% interface scale.
Each capture includes the full Studio window.

| Workflow state | Content size | Full-window observation |
| --- | --- | --- |
| Motion settings after Validate | 1440 × 900 | The rows align their Edit actions and show 70 mm wheel radius, 460 mm track width and the saved 24.5 rad/s override. The wheel names stay visible beside the measured values. |
| Invalid wheel speed | 1280 × 800 | The focused input is labeled in rad/s, the error appears directly below it, and Apply is disabled. Apply and Cancel sit above Use default and Edit JSON. |
| Advanced JSON fallback | 1024 × 640 | The same value is focused in the JSON field, and Edit value returns to the typed quantity. All four actions fit in the compact Inspector beside the complete graph. |
| Inherited Rust default | 1024 × 640 | The Inspector shows 20 rad/s with a Rust default label. Settings changed, Save and Undo are visible. |

The first native pass showed an ambiguous edit icon, repeated measurement names and an advanced editor action that wrapped below the compact Inspector.
The final pass uses aligned Edit text, gives the Solid names priority in the setting rows, and aligns the compact secondary actions beneath Apply and Cancel.
Typing an invalid number kept the draft open and prevented Apply.
Saving a valid 24.5 rad/s override preserved it on reopening the System.
Use default removed the override, and Undo restored the saved value.
Switching between value and JSON editing preserved the valid input and focused the active field.
Studio closed after the review.

Two 100-step Trusted Local CLI runs compared an explicit `20` override with the inherited `20.0` default.
They produced the same 38 port activity records, body and Joint state, and actuation, with no Host faults.
The source configuration and Run identities reflected the different inputs.
The SDK suite and 15 focused Studio checks passed, including the two Linux AArch64 application compilation checks.

### Live camera simulation, plots and Scenario results

The native macOS review used the RGB and depth camera bench with Trusted Local simulation and the repository's Scenario program.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Live RGB simulation | Light, 1440 × 900 | The transport shows Running. The enlarged 1920 × 1080 RGB preview shows the red target and reports that the sample is fresh, with its sample time and validity deadline. |
| Depth and stored energy | Light, 1024 × 640 | The 64 × 40 depth preview identifies the 0.02–5 m scale and black no-return pixels. The pinned supply trace stays visible when Depth is selected, and Fit values shows the fall to 99.913 J. |
| Scenario results and RGB Inspector | Light, 1280 × 800 | All four checks fit after resizing Results, and the camera preview remains visible in its own dock. |

A fitted supply energy plot and the depth Inspector in the compact Scenario view

The original preview left unused width beside the frame, and the depth image gave no scale for interpreting gray levels.
The updated preview uses more of the dock while preserving the original aspect ratio and displayed frame metadata.
The depth legend uses the captured model's clipping range.
Validity aligns with the other readings and uses the existing success and warning colors.
The original zero-based energy chart hid the small change in stored energy.
Fit values gives numeric charts an optional scale based on usable samples in the visible time window.

The free Scene advanced while the RGB Inspector showed fresh frames.
Pause held the captured reading, and Stop ended the run.
In the recorded Scenario, Studio passed all four checks for detection, Battery energy, reserve state and depth classification.
The detector reported 20.62 lx, and the depth Behavior reported an obstacle at 1.939 m.
Results could be resized while RGB stayed open, and Charts remained pinned while changing the selected capability and closing the Inspector.
Collapsing Charts kept the RGB Inspector visible.
All 22 focused chart, inspection and native playback checks passed.
Studio closed after the review.

#### Full-resolution camera timing

The same Scene ran headlessly with the optimized development build on Mac17,9 with macOS 26.6.2.
After a warm-up, two 100-step invocations took 1.01 s each, and two 1,100-step invocations took 7.79 s and 7.82 s.
The extra 2.0 s of simulated time took about 6.80 s of wall time, or 0.29 times real time.
All four runs finished with fresh 1920 × 1080 RGB and 64 × 40 depth frames and no Host faults.
This measures the headless Scene and native Host together, excluding the viewport renderer.
Reproduce the two step counts with `phoxal-studio run examples/perception/native-camera/scene.xml --native-hosts --steps 100` and `--steps 1100` under `/usr/bin/time -p`.

#### Parallel RGB generation

The December 1 architecture follow-up profiled the same full-resolution Scene after warming its native artifact cache.
In a six-second sample of the serial build, 785 of 803 main-thread samples were inside RGB pixel generation, with Rapier ray queries and pixel processing dominating that stack.
The optimized workbench uses one bounded CPU task pool to fill disjoint RGB rows against the same captured world.
Each ray uses the same visibility, depth limits and shading, and frame publication still waits for the entire image.

| Warm headless build | 100 steps | 1,100 steps | Wall time for the extra 2.0 s | Relative to real time |
| --- | --- | --- | --- | --- |
| Serial | 1.015 s, 1.066 s | 7.745 s, 7.793 s | 6.729 s | 0.297× |
| Parallel RGB | 0.489 s, 0.501 s | 1.578 s, 1.563 s | 1.075 s | 1.86× |

Both builds produced the same camera metadata and timestamps with the authored 1920 × 1080 RGB and 64 × 40 depth streams at 50 Hz.
The authored Scenario passed all four assertions and produced the identical sensor trace, which includes the serialized pixels and sample timing.
The benchmark covers this Scene with Trusted Local Hosts and excludes the desktop viewport renderer.

Full Studio window during 1920 × 1080 playback shows the sharp viewport target, its matching RGB preview, sample time and validity deadline, and 1.00× realtime pacing at 1440 × 900.
The playback speed and frame freshness remain visible alongside the Scene and controls at that size.
Pause retained the RGB sample, the depth Inspector showed a fresh 64 × 40 frame, and the Studio review instance closed after the run.
Performance at full resolution on a mobile robot with more complex geometry remains open.

### Expanded simulation sensor viewer

The December 2 macOS review reproduced a completed RGB Scenario whose Inspector still reported only **Fresh** and showed a thumbnail.
The revised Inspector identifies live, paused and recorded frames, and **Expand frame** opens a modeless window using the original sensor pixels.
The first expanded capture used full-width timing rows that took space from the image.
The final layout keeps timing next to the frame state in a compact row.
The initial compact depth window opened off-center, so the final window is centered and sized to its Studio owner when it opens.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Recorded RGB, Fit | Light, 1440 × 900 | The 1920 × 1080 RGB frame fits with the sample time and deadline together above it. The completed Scenario and the original Inspector are visible behind the separate window. |
| Recorded RGB, original pixels | Light, 1280 × 800 | **1:1 pixels** is selected and the horizontal and vertical scrollbars provide access to the rest of the 1920 × 1080 image. |
| Compact recorded depth | Light, 1024 × 640 | The centered window contains the entire 64 × 40 depth view and its range and no-return legend. **Fresh at capture** describes the recorded sample. |

Trusted Local execution passed the camera Scenario's four checks.
Escape closed the sensor window and returned to the capture, where the second camera could be selected.
The focused offscreen Run check verified a full 1920 × 1080 texture upload, paused and recorded freshness labels, and retirement on leaving the capture.
The native utility lifecycle and modal resize checks passed.
The Console shortcut and playback panel alignment tests failed both on the prior revision and after the sensor viewer change.
The December 2 follow-up passed the Console coexistence and playback alignment checks.
The paused restart and Scenario setup checks also passed after using the composed fixture's authored Switch contact label.
A separate native CLI run on the saved Robot V1 Scene observed both 28 × 16 OAK-D proxy streams without Host faults at 180 ms of simulated time.
The Robot V1 test demonstrates the current proxy streams, with full-resolution mobile performance and a perception-driven robot Scenario still open.
The Studio review instance was closed.

### Simulation transport and build recovery

The light-theme review used the native camera Scene, its detection Scenario and a disposable Scene with an intentional Rust compiler error.
At 1024 × 640 the previous bar gave the clock and measured factor the same small line and put Reset capture beside Stop.
The previous setup message left a single word on the next line.
The clock and measured factor now have dedicated readouts, capture maintenance has one menu, and the Linux setup notice wraps as a unit.
The first compact build dialog had its last disclosure against the scroll shadow.
The final dialog spaces that disclosure clear of the shadow and keeps the footer separate.

| State | Content size | What to inspect |
| --- | --- | --- |
| Running the Scene | 1440 × 900 | The elapsed clock and the measured factor are readable beside the four playback controls. The measured factor and requested Realtime pacing have separate labels. |
| Paused Scene after one step | 1280 × 800 | Pause is selected, the elapsed clock keeps its value, and the measured speed has no numeric value. Step remains reachable while paused. |
| Capture maintenance | 1024 × 640 | The menu opens into the viewport. View run data, Reset capture and Restart from current source fit, and playback stays above the Test tray. |
| Completed detection Scenario | 1280 × 800 | The completed clock, Run again, four passed checks and the seed remain visible without opening the test tray. |
| Rust compiler failure | 1024 × 640 | The centered dialog keeps the owner in view, presents the compiler message and source location, and keeps Open Code and Retry build in the footer. Show in Logs names the tray it opens. |

The native Scene clock advanced by 2 ms after Step, returned to zero after Reset capture and held while selecting Fast.
After Resume, the native run showed a measured 1.55×, then Stop restored Scene editing.
The test runner completed all four camera Scenario checks.
The build recovery review verified that Show in Logs opened the embedded tray and that Retry build asked for Trusted Local confirmation again.
The updated offscreen checks exercise the shared tray layout, the separate measured speed readout and the explicit retry through to a successful build.
The Studio review instance was closed.

### Managed System Build and Driver qualification

The native Light review used the Button-controlled indicator System in a disposable copy.
It exercised Develop → Build Simulation at the compact window size, opened Build Output while the build was running and confirmed the successful virtual Linux ARM64 application.
The first compiler failure put **Retry Build** first even though the dialog identified the editable Behavior.
The final dialog promotes **Open Code…** and keeps **Retry Build** adjacent, with source ownership, file location and the previous application visible without scrolling.

| State | Content size | What to inspect |
| --- | --- | --- |
| Building | 1024 × 640 | The preparation stage, current activity and Cancel Build are visible over the Develop graph. |
| Current application | 1024 × 640 | The Host profile, managed Linux backend, Rust target, build step and artifact size fit above the Close action. |
| Compiler recovery | 1024 × 640 | The compiler message identifies the Indicator Behavior and its source location. The previous application is marked Outdated and Open Code is primary. |

The managed Build checks covered cancellation, retention after failure and compiler diagnostics mapped to authored Behavior and Controller packages.
The managed Free Play checks verified Driver settings overrides, independent Host order and event delivery.
The CLI checks verified use of the originally selected Driver packages, workstation isolation and a release-ready System Build receipt with a managed Linux ELF and sealed source.
The disposable source was restored and the Studio review instance was closed.

### Shared builder and Raspberry Pi setup

The Apple silicon review used an isolated installation and three saved copies of the light-strip System.
Virtual Linux and Jetson Orin produced AArch64 executables.
The Raspberry Pi builder reused the shared Ubuntu launcher and cloned the ARM64 builder disk.
The shared builder retained its disk identity and the launcher and EFI checksums matched after Pi setup.
The CLI reported that a second Pi setup reused the installed tools.
The compile-only Pi build produced a 651,684-byte ARM EABI5 hard-float executable with `/lib/ld-linux-armhf.so.3` and wrote its receipt and Cargo lockfile before any Pi runtime was installed.
The Pi simulation later ran 262 steps with all three emitters on and zero Host faults.

The first review showed uneven spacing in the Build menu's download notice and used the generic build environment label while downloading only the Pi runtime.
The notice now aligns with the target name and has space above the action.
Build Output and the status bar name the Pi runtime and report its progress separately from the build tools.
The final review canceled an in-progress runtime preparation from Build Output and returned to **Prepare and Build**.
The review instance of Studio was closed after testing.

| State | What to inspect |
| --- | --- |
| Downloading Pi build tools | The Hardware Inspector shows the target, transfer count and Cancel check while reusing the shared builder. |
| Preparing the Pi simulation | The menu identifies the remaining runtime download and keeps Prepare and Build in the same position. |
| Downloading the Pi runtime | The full Develop workspace shows the named runtime stage in the status bar and the amount and Cancel Build in Build Output. |
| Current Pi application | The dialog identifies the System, Host profile, Rust target, 2 ms step and executable size. |

#### Native build tools for a Raspberry Pi target

A disposable Light Panel Project added a Cargo build dependency that verifies it runs on ARM64 and invokes `gperf --version` during compilation.
The original CLI rejected `build = ["gperf"]` on that build dependency as a Raspberry Pi target-library request.
The updated CLI installed `gperf` 3.1-1build1 on the derived ARM64 builder while retaining the exact cross-toolchain package pins.
The resulting 658,624-byte ARM EABI5 executable used `/lib/ld-linux-armhf.so.3`.
The warm build reproduced its executable, Cargo lockfile and source revision.
The same Project completed 20 managed Raspberry Pi simulation steps with no Host faults.

A target `build = ["libusb-1.0-0-dev"]` declaration reported the missing ARM32 sysroot support and named the exact package.
A conflicting `gcc-arm-linux-gnueabihf` version failed against the pinned toolchain selector before provisioning.
Both rejected builds left the destination without an application.

In Studio, **Develop → Build → Build Simulation** changed the status from **Raspberry Pi 2B · Building…** to **Raspberry Pi 2B · Current**.
The full Develop window kept the Controller-to-Driver link in view and the target status visible after closing Build Output.
The dialog kept the authored System Host, Raspberry Pi OS profile, ARMv7 Rust target, step size and executable size visible above **Close**.
The review instance of Studio was closed.

#### Checking installed ARM32 packages

The saved Light Panel declared `libc6-dev` for its ARM32 build and `libusb-1.0-0` for simulation, with `gperf` still declared by an ARM64 build dependency.
The packaged CLI admitted the existing packages, exported an ARMv7 ELF that links `libusb-1.0.so.0`, and ran a Controller that reads the library version on startup.
The managed Pi simulation finished 20 steps with zero Host faults.
An incompatible copy requested `libusb-1.0-0=1` and a missing build package.
The CLI reported the installed version `2:1.0.28-1` and the missing package in the same diagnostic, before the fixture's Cargo build script ran.
It produced no application at the requested destination.
In Studio, the full Develop window showed the failed Raspberry Pi target, but the first Build Output dialog hid both package details under **Compiler output**.
The repeated review showed the package names and installed version in the main notice, with the copyable diagnostic under **Build details** and both actions visible below it.
Studio was closed after review.

### Paused Run recovery

The compact native review paused the Button-controlled indicator Scene and restarted it after adding a deliberate compiler error to the Indicator Behavior in a disposable copy.
The initial dialog listed every package before the diagnostic and put **Retry build** first.
The revised dialog shows the failing Behavior and file first, keeps the package inventory under **Build context**, and offers **Open Code…** for the editable source.

| State | Content size | What to inspect |
| --- | --- | --- |
| Failed restart with retained capture | 1024 × 640 | The Behavior and file location are visible above the retained capture notice. The paused clock behind the dialog still reads 19.062 seconds. |
| Successful retry | 1024 × 640 | The fresh capture remains paused at zero. The playback row and Structure remain visible. |

The managed checks verified that source navigation and an advisory Driver check leave the paused capture and observations intact.
They also verified that a pending source draft blocks Retry and that successful recovery clears the old diagnostics.
The disposable source was restored and the Studio review instance was closed.

### Controlled Rover capture in managed Linux

The native Light review opened a disposable Controlled Rover Scene and ran it through the ordinary **Play** action.
The rover remained visible while preparation compiled the authored Drivers and Behaviors.
The first compact Build Output repeated the scene and dialog titles and placed the executable size against the scroll shadow.
The revised dialog names the captured scene in its header and groups the computing origin, build profile, Rust target and application size together above the footer.

| State | Content size | What to inspect |
| --- | --- | --- |
| Preparing the Rover | 1024 × 640 | The geometry, scene structure, preparation stage and Cancel action remain visible. |
| Captured Rover application | 1024 × 640 | Controlled Rover is the dialog heading. The virtual Linux ARM64 profile, Rust target and executable size are readable without scrolling. |

After closing Build Output, a single Step advanced the paused simulation from 7.982 seconds to 7.984 seconds.
The focused passive suites passed with a fresh state directory and no preinstalled runtime or builder.
The CLI exported a release-ready managed Linux ARM64 application with a Cargo lockfile, matching payload digests and a source seal.
The managed motor checks covered retaining a rotational capture after a failed linear rebuild, admitting an exactly funded callback, and rejecting an unfunded callback.
Forty of the 42 migrated fixtures passed the initial suite, and both failures passed targeted reruns after the motor fixture and callback budget corrections.
The review stopped playback and closed the Studio instance.

### Opening a simulation preview from Design

The compact native review followed the Button-controlled indicator System from Design into Test.
The original **Try** action switched to Test and left playback stopped.
**Open Simulation** opens a **Simulation preview** on Default ground with **Play** ready, **Return to source**, and **Save as Scenario**.
The compact header separates the temporary preview status from the System under test role.
The save dialog identifies the simulation preview and suggests **Button-controlled indicator Scenario**.
It shows the path relative to the Project, with the full path available on hover.
The review cancelled the save dialog after confirming the proposed name.

| Full-window capture | What to inspect |
| --- | --- |
| Open Simulation in Design | The action fits between Create Scenario and Save in a 1024 × 672 Light window including its title bar. |
| Stopped simulation preview | The window and workspace identify the preview, the environment is Default ground, and the playback row says Ready to play. |
| Save as Scenario | The suggested name and the Project-relative Scenario file fit above the destination review action. |

**Play** admitted a managed simulation, and **Pause** held the clock at 6.288 seconds.
After returning to Design, **Return to simulation · Paused** reopened the same capture at 6.288 seconds.
Sixteen focused checks passed, including Project Scenario registration, compact header layout, and source restoration.
The disposable fixture matched the checkout after the review, and the Studio instance was closed.

### CLI authoring and simulation handoff

On Apple silicon, the rehearsal started with `project create` and two `component create` calls.
A revision-checked grouped edit added a 160 × 110 mm plate with an 8 mm through bore, added a smaller block, and placed both Components in the Project System.
The dry run reported all three candidate source revisions before the CLI saved the batch.
The original review opened the Project manifest through Welcome and attempted to simulate the unjoined parts.
Studio opened a generic error over the assembly and expanded the Console with the physical graph diagnostic.

Design now disables **Open Simulation** while the active assembly has unjoined physical groups.
The card explains what to do and opens the existing surface picker through **Connect parts…**.
The accessibility description explains the disabled action, and the attempt leaves the Console closed.
At 1025 × 672, the loose bodies, guidance and Simulation action all fit together.

![Compact Design window showing the assembly and the connection prerequisite](images/design-review-2026-12-03-cli-simulation-handoff/connect-before-simulation-compact.jpg)

With Studio open, a second CLI batch repositioned and rigidly attached the block.
Both changes appeared together, and the saved System checksum stayed unchanged until Save.
Undo restored the loose pair and the disabled simulation action, and Redo restored the connected assembly and the available action.
Save, **Open Simulation** and **Play** ran the assembly on Default ground with the clock advancing.
The Quick View identifies this run as **Passive simulation** in one line.

![Compact simulation window showing the connected assembly during passive playback](images/design-review-2026-12-03-cli-simulation-handoff/passive-simulation-compact.jpg)

After Pause, **Save as Scenario** described the locally owned System and showed the expected destination for this Project without a Library pin.
Studio saved the Scenario, returned to **Ready to play**, and closed after review.
The CLI reopened the saved Scenario, completed 40 steps with no Host faults, and reported two authored Solids joined as one rigid solver body.
The CLI help now shows the required `--definition` argument and how to repeat it for multiple targets.

### Solid appearance authored from the CLI

The original CLI could author the RS PRO 238-9721 motor's geometry but had no edit for its steel housing, bronze bearing or yellow brush cap colors.
In a disposable copy of the motor Project, a single dry-run batch reported the candidate revision for ten Solid color edits.
Applying that batch through the CLI repainted the model while Design stayed on the assembled System.
The full-window review showed that the cap, bearing and shaft remained distinct at the same camera angle.
Undo restored all ten previous colors together, and Redo brought back the applied palette.
The Component checksum stayed unchanged until the CLI saved the reviewed revision.
Solid inspection reported the saved sRGB color, and the geometry and pose matched the baseline.
The saved Project rendered with those colors through `viewport render` after Studio closed.
In a separate saved GLB fixture, the CLI applied an RGB override through the single-definition edit command and restored the original XML and GLB checksums when the override was cleared.

![Full Studio window showing the motor with Solid colors applied by the CLI](images/design-review-2026-12-03-cli-solid-appearance/motor-painted-native.jpg)

### Full motor authoring in one CLI transaction

The previous CLI rejected the compact 19,398-byte RS PRO 238-9721 request and rejected a smaller edit file containing 33 operations.
The same 50,556-byte readable request now applies 73 operations across a fresh Project's Component and System.
The batch includes the parametric CAD, ten Solid appearances, Mounts, the shaft Joint, and assembly placement.
Dry-run and apply reported identical candidate revisions in both saved mode and live Studio.
One native Undo restored both original revisions, one Redo restored both candidate revisions, and the CLI saved the reviewed pair.
Reapplying the original request returned a revision conflict.

The empty System camera originally left the motor a few pixels wide after its geometry loaded.
Studio now frames the first geometry as soon as its bounds are ready.
Later edits keep the engineer's camera.

![Full Studio window before the framing fix, with the motor just visible at the grid origin](images/design-review-2026-12-03-cli-motor-transaction/before.jpg)

![Full Studio window after the CLI applies and automatically frames the colored motor](images/design-review-2026-12-03-cli-motor-transaction/after.jpg)

**Open Simulation** brought the saved motor into a temporary preview, where Studio showed **Passive simulation** and the running clock advanced.
A saved Scenario built from the same headless transaction finished 40 steps with ten Solids, one Joint, and no Host faults.
Studio closed after the temporary preview review.

### Framing a simulation while geometry loads

In a fresh motor session, opening **Simulation preview** and pressing **Play** during loading could leave the motor a few pixels wide even after the clock started.
The saved source and runtime geometry were valid, and **Frame all** restored a legible view.
The framing request now survives the save at Play and the separate arrival of mesh, mount and Run data.
Moving the camera or changing the authored view still cancels the pending frame.

![Full Studio window with the motor just visible beneath its label during the original paused run](images/design-review-2026-12-03-simulation-framing/before.jpg)

The corrected motor stays visible when playback starts during model preparation.
Quick View shows **Passive simulation** without repeating the title already used in the Project header.
The desktop check covered Play and Pause.
The minimum-size check covered Resume and Pause, and returning to Design kept the run paused.
The Project, System and Component checksums matched the saved originals after Studio closed.

![Full native Studio window showing the automatically framed paused motor](images/design-review-2026-12-03-simulation-framing/desktop.jpg)

![Minimum-size native Studio window with the motor and playback controls in view](images/design-review-2026-12-03-simulation-framing/compact.jpg)

### Running a saved Component or System directly

The built-in CLI previously rejected the motor's saved System even though **Open Simulation** could run it on Default ground.
The same command now previews a saved Component, System or Project entry for a fixed number of steps.
The motor Component ran for 40 steps and reported two solver bodies and its passive shaft Joint.
The mounted motor and its saved Scenario produced identical body poses and shaft movement after 40 steps with no Host faults.
The source checksums matched after the runs, and the CLI discarded its temporary Scene.
Controlled Rover ran directly from its saved System through managed Linux and completed 40 powered steps without Host faults.

| Full-window check | Observation |
| --- | --- |
| Design, 1440 × 900 | The assembled motor and blue test hub fit to the right of the Assembly Browser. |
| Opening Simulation, 1440 × 900 | The ground, subject name and return and save actions fit in the context row. Loading status stays in the workbench while the Scene's geometry prepares. |
| Paused, 1440 × 900 and 1280 × 800 | The original subject role read like a label for “Simulation preview”. The revised row names the System alongside the selected Scene, and the viewport keeps the motor and its hub clear of Structure and playback. |
| Paused, 1024 × 640 | The Structure row truncates the long motor name, while the full name is visible in the context row and the return and save actions remain reachable. |
| Close preview, 1024 × 640 | The first confirmation clipped the Save as Scenario hint. The adjusted body leaves both lines and both actions visible. |

A close-up static view lost the freely rolling motor after a few seconds.
**Frame Robot** found it again, and **Follow Robot** kept it visible through Pause and resize.
Studio closed after review of the disposable assembly.

![Full compact Studio window with the named System and the paused motor in view](images/design-review-2026-12-03-direct-simulation/compact.jpg)

![Full compact Studio window with both close-preview instructions and actions visible](images/design-review-2026-12-03-direct-simulation/close-preview.jpg)

### Keeping prepared geometry when opening Simulation

On the previous build, the assembled RS PRO motor and its hub disappeared from the viewport immediately after **Open Simulation**.
The full desktop window showed Default ground and the selected System, with an empty canvas and **Checking setup…** while the same meshes loaded again.
The rebuilt window showed the prepared model and **Ready to play** in the first observed preview frame.
The motor and hub fit to the right of Structure, with the playback controls clear below the model.

Play still captured and prepared the physics world before the clock advanced.
The freely rolling motor could leave a static close-up, and **Follow Robot** brought it back into view.
Pausing, returning to Design and reopening Simulation kept the clock at 16.016 seconds.
The compact window kept the motor, its hub and the playback controls visible.
The Studio instance was closed after review, and all saved XML checksums matched.

The regression uses an imported Component and an additional Scene participant.
It verifies immediate reuse of the subject mesh, preparation of the new participant, and invalidation when the subject's file changes.

![Full compact Studio window after returning to the same paused motor simulation](images/design-review-2026-12-03-preview-continuity/paused.jpg)

### Controlling the design preview from the CLI

The previous build rejected live CLI inspection in Design and stopped advertising the Project when **Open Simulation** opened a temporary preview.
The rebuilt CLI inspected the saved RS PRO motor System in Design and started it on Default ground.
It paused at tick 30, stepped to tick 31, returned the shaft observation, and rejected a second request using the older state revision.
The native **Step** button advanced the same session to tick 32, which the CLI read back before stopping the run.
Project and session selectors both resolved the preview, and viewport capture recorded the saved System path.
Studio closed after the check, and all six authored XML files retained their checksums.

The full desktop and compact windows kept the motor clear of Structure and playback.
The Scene row now reads **System under test** when the Project header already names the System.
At 1024 × 640 the Structure row truncates the long name, which still appears in full in the Project header.

![Full compact Studio window with the motor paused at 64 milliseconds after a native Step](images/design-review-2026-12-03-live-preview/compact.jpg)

### Following CLI Build, Run and Test progress

The previous CLI left both output streams empty while the RS PRO motor run prepared its CAD.
The rebuilt CLI reported source resolution, Default ground preparation and physics geometry, including the elapsed time during geometry preparation.
A 40-step run returned valid JSON and zero Host faults.
A second run accepted Ctrl-C during geometry preparation, returned a cancellation diagnostic and left standard output empty.

The Button Indicator simulation build reported compilation progress through a 30-second quiet phase and exported its application, Cargo lockfile and JSON receipt.
The Scenario for the same Project distinguished preparation of the Rust program, simulation initialization and test execution.
All three checks passed at seed 7, and the report parsed as JSON.
The progress lines appeared on standard error throughout.

### Exporting sampled camera frames without Studio

The previous headless Run reported the dimensions and timing of both Native Camera samples but only the live Studio session could export the pixels.
With Studio closed, a 17-step CLI run saved the fresh 1920 × 1080 RGB image and the 64 × 40 raw 16-bit depth image in separate invocations.
Both frames were sampled and delivered at 20 ms, with a validity deadline of 60 ms.
In a second comparison, pausing the native Run at tick 131 preserved the frames sampled at 260 ms.
The headless replay through tick 131 returned the same intrinsics, timing, and validity, and both exported PNG files matched the corresponding live exports byte for byte.

The CLI regression decodes both image formats.
It measures the known depth target at 1,880 mm, preserves a zero for no return, and rejects an export before the first sample.
It also verifies that an occupied output path is rejected before simulation and keeps the original file.

The full desktop window showed the RGB preview and sample timing beside the Scene and Structure.
At 1024 × 640 the docked Run data panel could leave too little room for Structure, and **Show Structure** left it hidden.
The corrected action closes Run data when Structure needs the space.
Selecting Depth then reopened its analysis with the model, depth image, resolution, clipping range and no-return legend visible in the compact window.
Both steps retained the same paused capture and tick.
Studio stopped the simulation and closed after review.

![Full compact Studio window after restoring Structure in the paused Scene](images/design-review-2026-12-03-camera-export/compact-structure.jpg)

![Full compact Studio window showing the paused 16-bit depth sample](images/design-review-2026-12-03-camera-export/compact-depth.jpg)

### Keeping the Scenario name visible in Test

The full Button Indicator window cut off “The indicator follows the physical button” during viewport test preparation despite unused space in the row.
The Scenario title now uses the space available after the return action while reserving room for Scene and System context and respecting the capture actions on the right.
At 1440 × 900 the full name and both roles were visible above the unchanged model and the initialization panel.
The completed capture retained the full name, both roles and its read-only status at 1280 × 800 and at 1024 × 640.
The compact footer showed all three checks passed at seed 1.
Studio closed after the review.

![Full desktop Studio window showing the complete Scenario name and initialization stage](images/design-review-2026-12-03-cli-progress/scenario-desktop.jpg)

![Full compact Studio window retaining the complete Scenario name and passing test status](images/design-review-2026-12-03-cli-progress/scenario-compact.jpg)

### Opening CLI-created Components in an empty System

The bundled CLI created Bracket Workshop, registered Mounting bracket and Workbench base, and added an editable extrusion to each definition.
The Project still had no occurrences when it opened in Design.
The original UI offered **Open Simulation** and displayed a generic failure when pressed.
Its empty-viewport action also opened a native file picker even though both Components were already in the Project.

**Open Simulation** now explains the prerequisite while the System is empty.
**Add Existing Component…** offers the current Project, the Library, and a file directly from the viewport.
At 1024 × 672, the disabled action remained visible and all three choices fit below the prompt with keyboard focus on the Project choice.

![Compact full Studio window showing the empty assembly and its three Component sources](images/design-review-2026-12-03-empty-assembly/compact-sources.jpg)

At 1440 × 932, the Project picker showed both authored names and paths and enabled **Review placement** after choosing the bracket.
Placing it enabled **Open Simulation**.
Undo restored the empty System, and its saved checksum still matched the original.
Redo and Save retained the occurrence, and **Play** ran the bracket as a passive simulation.
The run stopped, Studio closed, and the bundled CLI validated the saved Project.

![Full Studio window showing the Project Component picker with both CLI-created definitions](images/design-review-2026-12-03-empty-assembly/project-picker.jpg)

### Powered simulation from a fresh Project

The bundled CLI created and validated a Project from Phoxal Robot V1 in Library `v0.1.0`.
In Studio, **Open Simulation** opened the temporary setup, and **Place on Ground** cleared the initial ground intersection before **Play**.
With an empty build environment, the first run reported download and application preparation stages before the rover started.
The first full-window review found that the idle download notice did not identify what would start it, and that Quick View covered the lower rows of Structure during playback.

The updated preview says **Play downloads 617 MB** before the transfer on a clean profile.
Quick View sits beside Structure at the bottom of the clear viewport.
During the powered run, the selected rover, its Structure rows, its power and execution status, and the playback controls stayed visible together at 1440 × 932 and 1024 × 672, including the title bar.

![Fresh Studio preview showing the first Play download size](images/design-review-2026-12-03-powered-simulation/first-play.jpg)

![Full desktop window showing the running rover and Quick View beside Structure](images/design-review-2026-12-03-powered-simulation/running-desktop.jpg)

![Compact full window showing the paused rover and unobstructed Structure](images/design-review-2026-12-03-powered-simulation/paused-compact.jpg)

The clock advanced during playback and stayed at 18.100 seconds while paused.
Stop returned the transport to **Ready to play**, and **Return to source** reopened Design with a valid System whose checksum matched the original.
Studio closed after the rehearsal.

### Robot V1 measured drive

The [Measured drive Scenario](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/drive_distance.scenario.xml) uses the saved four-wheel Robot V1, its two DDSM115 Drivers and the shared Library odometry Behavior.
The first native run passed all checks, but the Scenario title clipped in the document switcher and Structure showed identifiers such as `battery_mount` and `camera`.
The revised fixture uses a shorter title and labels its assembled parts and mounts.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Completed run | Light, 1440 × 900 | The document switcher shows the entire Scenario name. Structure identifies the robot, its mounts and major Components by name. |
| Measured displacement | Light, 1280 × 800 | The result compares 152 mm of movement with the 151 mm estimate while the assembled robot remains visible in the viewport. |
| Compact results | Light, 1024 × 640 | Expanded Results shows all three checks, the final speed and the 15 mm overrun while preserving the read-only capture and Run again action. |

Studio ran the test in the viewport with Trusted Local execution at seed 1 and reported all three checks passing.
The native CLI repeated the results at seeds 7 and 13.
Study the separate hardware and model limitations in the [implementation plan](IMPLEMENTATION.md#review-after-the-11-native-workflows).
The Studio review instance was closed.

### Full-resolution camera tracing on Robot V1

The benchmark used a disposable copy of the saved Robot V1 assembly and its **Measured drive** Scenario on Mac17,9 with macOS 26.6.2.
In the copied OAK-D hardware definition, the authored color stream was 1920 × 1080 at intrinsics `1392 1062 960 540`, and the depth stream was 640 × 400 at `432 360 320 200`.
Both retained their 34 ms period, 102 ms freshness window and clipping limits.
The Scenario used seed 7, a 1 ms physics step, the two real Driver packages in Trusted Local simulation and the original odometry program.

The earlier implementation serialized and hashed every retained camera reading at every Scenario boundary.
In the profiled baseline, 291 of 308 main-thread samples were under camera serialization or the associated SHA-256 compression.
The new trace hashes the immutable camera pixels, dimensions, format and intrinsics once per frame.
It still records delivery time, sample time, deadline and validity at every boundary.
The camera portion of the digest changes with the encoding.

| Native Scenario with full-resolution streams | Logical duration | Execution wall time | Outcome |
| --- | --- | --- | --- |
| Earlier report hashing | 1.161 s | 106.68 s | Passed 3/3 |
| Per-frame digest, CLI repeats | 1.161 s | 3.13 s, 3.09 s | Passed 3/3 |
| Per-frame digest, Studio viewport | 1.161 s | 3.68 s | Passed 3/3 |

The Scenario used the same saved Robot V1 geometry, sensors, power, wheel Drivers and public Controller in all runs.
At the target of 150 mm, the chassis traveled 152 mm and the wheel estimate was 151 mm.
It stopped with 15 mm of overrun and retained the same Joint trace across the benchmark.
Both optimized CLI runs and the Studio-exported report from the same build matched in sensor trace, configuration, final truth and all three assertions.
The neutral-ground Scene took 0.67 s and 0.55 s for 102 steps and 3.06 s and 3.02 s for 1,102 steps in two warmed headless runs.
That is about 0.41× real time for the added second, excluding Scenario reporting and viewport rendering.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Recorded mobile RGB | Light, 1440 × 900 | **Frame all** fits the rover beside the Inspector after opening it narrowed the viewport. The recorded 1920 × 1080 stream is fresh at capture and the result strip shows three passed checks. |
| Recorded mobile depth | Light, 1440 × 900 | The 640 × 400 depth stream carries the same sample time as RGB. The legend distinguishes ground returns from black no-return pixels on the neutral Scene. |

Both frames were sampled at 1.156 s simulated time with a deadline of 1.258 s.
The high-resolution model was used for this benchmark and the shipped OAK-D proxy keeps its authored dimensions.
The Scenario exercises wheel motion with the cameras running.
Perception-driven motion, manipulation and physical camera qualification remain open.
The Studio review instance was closed.

#### Parallel depth generation on Robot V1

The same Robot V1 benchmark used 1920 × 1080 color, 640 × 400 depth and the authored 34 ms period for both streams.
A five-second profile recorded 322 of 951 main-thread samples inside serial depth generation.
Large depth frames now use the same bounded camera workers as RGB, with each task writing disjoint rows.
Small frames use the straight serial path.

| Warm headless build | Wall time for an added simulated second, three paired runs | Median throughput |
| --- | --- | --- |
| Serial depth | 2.17 s, 2.38 s, 2.53 s | 0.42× real time |
| Parallel depth | 1.63 s, 1.64 s, 1.69 s | 0.61× real time |

Each pair used 102 and 1,102 steps of the neutral-ground Scene at a 1 ms physics step.
The seed-7 Measured drive Scenario retained both rendered streams' sensor trace, wheel-motion trace, final truth and all three assertions across the change.
The full Studio window shows the whole robot after using **Frame all** to fit the viewport beside Run data.
The result strip shows three passed checks and the recorded 640 × 400 depth frame shows its range, no-return legend and sample freshness.
The Studio review instance was closed.

#### Camera ray traversal on Robot V1

The engineering refinement prioritized measurement of full-resolution generation and transport.
A five-second profile of the same neutral-ground Scene found that camera workers spent much of their running time in ray traversal through the physics broad phase.
An experiment that separated shadow queries and precomputed light constants preserved the trace, with a small throughput change from 0.62× to 0.65× real time.
The retained implementation builds a camera index of committed analytic colliders, leaving imported geometry to its visible triangles.
Camera housing exclusions, shadow rays, alpha handling, and depth quantization still use the existing paths.

| Warm headless build | Wall time for an added simulated second, three paired runs | Median throughput |
| --- | --- | --- |
| Physics broad phase | 1.742 s, 1.766 s, 1.832 s | 0.57× real time |
| Analytic camera index | 1.092 s, 1.095 s, 1.113 s | 0.91× real time |

Each pair used 102 and 1,102 steps at 1 ms with 1920 × 1080 color and 640 × 400 depth sampled every 34 ms.
The native seed-7 Measured drive Scenario preserved the full sensor and Joint trace digests, the final truth and all three assertions.
The same Scenario matched on managed Linux for both Driver and Scenario execution.
In native Studio, Play and Pause reached tick 15,063.
The exported RGB and depth PNGs both carried a 15.062 s sample time and a 15.164 s deadline, and the paused tick stayed fixed during both exports.
Stop returned Studio to its ready state, the saved Scene was byte identical, and the review instance was closed.

### Project lifecycle from Welcome to release

The native macOS review used a new Robot Project for save and reopen, Twin articulated arms for the Library and bill of materials, and a disposable copy of Button-controlled indicator for the release.
The captures use the Light theme at 100% interface scale.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Welcome after saving | Light, 1440 × 900 | New Project and Open Project stay prominent. The recent Project shows the saved name, Robot type and location. |
| Bundled Library search | Light, 1440 × 900 | The Components filter and gearmotor search show two results without repeating the kind on each row. The selected gearmotor exposes driver members and resource needs while Open Read-only stays in the footer. |
| Twin articulated arms bill of materials | Light, 1280 × 800 | Row dividers keep procurement details with each Component. Quantity and modeled material use aligned columns, and unspecified details are visible. |
| Create Release from a passing Scenario | Light, 1440 × 900 | The named Scenario artifact, execution environment, passing case count and Save Release action fit in one view. The passing run remains visible behind the dialog. |
| Release created | Light, 1440 × 900 | The success notice names the ZIP and its saved location. Closing the task returns to the Scenario results. |

Studio saved and closed the incomplete Workshop Draft Project from its unsaved-change prompt.
The recent entry reopened the Project with Component 1, its Box and the saved System occurrence.
The Library opened the bundled gearmotor with the Read-only indicator.
The bill of materials counted two arm links, two shoulder mounts, two gearmotors and one test stand.
The taller window and separated rows keep the first four quantities and their procurement details visible without scrolling at the reviewed size.
The Library also gained an explicit gutter beside the details panel, with the package UID and Library commit available under Source identity.

Button-controlled indicator passed all three Trusted Local Scenario checks before export.
The disposable Project included its SDK and macros sources so that the captured Cargo dependencies belonged to the release source.
The release dialog opened directly from the captured results and wrote a ZIP containing the application, the Scenario program, their Cargo lockfiles and the passing report.
All 78 manifest entries matched their declared size and SHA-256, and the application and Scenario executable matched their recorded run digests.
Portable packaging for pinned or external dependencies and physical artifacts is tracked in [Implementation](IMPLEMENTATION.md).
Studio closed after the review.
All 61 focused Studio checks passed, and the CLI bracket-fit test also verified the repeated Component quantity.

### Hardware Test on an emulated Development Host

The native macOS Studio review connected to an enrolled Ubuntu ARM64 guest with an emulated PL061 GPIO controller.
The Jetson Orin Nano label identifies the candidate's build target.
The development Host in these screenshots is the guest.
Physical Raspberry Pi and Jetson GPIO qualification is still pending.

| State | Theme and size | What to inspect |
| --- | --- | --- |
| Ready and disarmed | Light, 1440 × 900 | The separate Host and candidate sections identify the connected environment and binary target. Execution shows that two slots are initialized with GPIO disabled. |
| Authorized supervised test | Light, 1280 × 800 | The current mode, maximum duration, pinned Stop Test and the staged command receipt are all visible. |
| Stop requested | Light, 1024 × 640 | Both execution labels show the pending request, the button cannot be pressed twice, and Studio waits for Host confirmation. |
| Stopped and released | Light, 1280 × 800 | The Host reports that it released resources after the workstation request. The last command receipt remains visible, and the Simulation tab is enabled again. |
| Connection lost | Light, 1024 × 640 | Studio reports an unknown current state. The earlier active phase is labeled as the last Host report, and Stop is disabled while disconnected. |
| Reconnected after supervision expired | Light, 1024 × 640 | The Host's confirmed release replaces the unknown state. The expiry reason is visible and the technical diagnostic is under Supervision details. |

Studio built, transferred and prepared the GPIO bench application after checking its runtime requirements.
A supervised Command with a 700 ms lifetime drove the emulated GPIO line high and it returned low.
For the pending Stop capture, a loopback relay delayed replies while Studio waited for the Host's result.
The Host confirmed requested Stop and the GPIO line became unclaimed.
An independent run interrupted the Studio connection through the relay.
The terminal Host status reported expired supervision and the guest again recorded release of the line.
Studio only showed confirmed release after reconnecting and receiving the terminal status.

The earlier connection-loss screen presented the cached active phase as current beside the unknown warning and left the transport error at the top of the page.
The updated Execution panel leads with the current status and keeps the previous report and diagnostic distinct.
The compact layout keeps the critical states above the fold, with additional runtime requirements reachable by scrolling.
After confirmation, Studio returned to Simulation and the review instance and guest closed.
All nine focused Studio tests passed, including the regression for Stop requests taking priority over a cached active report.

### Emulated Host identification

The native Hardware Test review used the GPIO LED bench with a Jetson Orin Nano candidate and an enrolled Ubuntu ARM64 guest.
The guest declared its environment when starting `phoxal-host`, and the CLI reported the same environment after authenticating the Host.
Studio shows **Emulated Host** in the connection and execution views while **Hardware Candidate** names the target.
The empty candidate section gives build guidance appropriate to the current connection.

| State | What to inspect |
| --- | --- |
| Before activation | The pinned strip and confirmation both identify the emulated Host, and the candidate still identifies Jetson Orin Nano. |
| Resources released | The Host stays identified when the elapsed timer ends the supervised test. |

Studio built and transferred the candidate, verified packages and prepared the application with Driver I/O disabled.
The five-second supervised run toggled the emulated GPIO line, released it at expiry and showed the confirmed outcome.
Studio and the emulated guest were closed after testing.

### Local Development Host discovery

Hardware Test now starts with **Find Nearby Hosts** and **Enter Address…**.
The address and enrollment folder fields open only when needed.
After a successful connection the Project remembers the address and enrollment, and the next **Connect** authenticates the Host again.
The review kept the manual address path visually secondary and gave the empty search state guidance for the first macOS permission prompt.

| State | What to inspect |
| --- | --- |
| First local network request | macOS asks for Local Network access over the Hardware workspace. |
| Remembered Host | Studio shows the saved address and an explicit Connect action. The network search and manual address are available without expanding both input fields. |

The Linux guest browsed and found its own service advertisement.
The macOS CLI found a real and a conflicting advertisement published by the fixture's workstation relay.
The real candidate authenticated with the saved enrollment, and a candidate with a mismatched fingerprint was rejected after TLS authentication.
The offscreen Workbench check verified nearby selection and the explicit enrollment and connection actions.
Native Studio authenticated the guest through manual address entry and reconnected using the remembered settings.
The packaged app's populated discovery list still needs manual macOS Local Network approval for native qualification. [Apple local network privacy](https://developer.apple.com/documentation/technotes/tn3179-understanding-local-network-privacy)
Studio and the fixture were closed after testing.

### First Development Host enrollment in Studio

The native review started with a fresh Studio profile and a disposable Ubuntu ARM64 Development Host.
Studio opened the invitation in the macOS picker and kept export disabled when the pasted fingerprint differed from the one in the invitation.
Pasting the matching fingerprint from the Host terminal enabled **Save Enrollment Request…**.
The saved file contained only public enrollment data, and Studio kept the private identity in its local profile.
The Host operator used the fingerprint copied from Studio to approve the request before starting the service.
Studio authenticated the guest after the operator entered its address and chose **Connect**.
The guest confirmed that its GPIO lines were released at shutdown, and Studio was closed.

The first full-window review showed that the approval instructions blended into the other Host controls and the manual connection form showed a long internal path.
The retest used a distinct request card with two actions on one row and a short locally saved enrollment status.
The native Save dialog displayed the export name and destination over the verified invitation.

| State | What to inspect |
| --- | --- |
| Mismatched fingerprint | The error appears beside the input and export stays disabled. |
| Request saved | The file, fingerprint and approval instructions appear together above the connection actions. |
| Address entered | Studio shows its saved identity without surfacing the internal directory. |
| Authenticated guest | The Host reads **Connected · Enrolled** and the execution summary remains idle. |
| Request restored after restart | The restored card names the Host and shows the request filename, fingerprint and approval instructions together. |

The restart retest closed Studio before Host approval and reopened the same Project in the same profile.
The restored card showed the same file and workstation fingerprint.
The full-window review added the Host name to the card, grouped the fingerprint into two equal rows and made the hide and show actions explicit.
The operator approved the original request on the guest using the fingerprint copied from the restored card.
Entering the guest's address used the saved local identity, and only an authenticated **Connect** replaced the pending request with a remembered endpoint.
Studio and the guest were closed after the retest.

### Hardware-only Driver settings in Develop

The review used a GPIO sensor with one hardware Provider installed twice in a disposable System.
The hardware workspace had no simulation member or simulation mappings.
Before the fix, opening **Settings…** for Right sensor requested a simulation provider.
Studio now reads the hardware Provider’s typed metadata from a compiler object for the System’s authored target.
The same native workflow was exercised with Jetson Linux ARM64 and Raspberry Pi OS ARM32 before either was connected to a Development Host.

The full-window review replaced repeated occurrence names with the Component source name where it adds context.
The Inspector places Apply and Cancel together and keeps Retry and Cancel above expandable build output.
After a deliberately broken Provider compile, repairing the fixture and choosing **Retry** returned the typed fields.
Switching occurrences closes an untouched settings panel and preserves a pending edit until the operator applies or cancels it.

| State | What to inspect |
| --- | --- |
| Right sensor override | The Raspberry Pi target stays visible while delay reads 0.38 s and the timeout keeps its Component default of 0.70 s. |
| Left sensor defaults | The other occurrence keeps its Rust delay default of 0.10 s and the same Component timeout. |

Studio saved the 0.38 s delay on Right sensor alone, and the saved Component still declared a 0.70 s timeout.
Moving away from an uncommitted Left sensor edit and returning restored that draft.
Cancel cleared it without changing either Project's saved settings.
Studio was closed after review.

### Hardware test evidence in a local release

The native macOS review used the GPIO LED bench's Jetson Orin Nano build and an authenticated Ubuntu ARM64 guest with emulated GPIO.
The build-only release preview showed that no hardware test report was included, and the CLI rejected a report request while the test was disarmed.
Studio staged the candidate, verified its runtime requirements and ran a supervised five-second test.
The Host reported 998 callbacks, an elapsed duration and confirmed resource release.

The full-window review put report availability beside the stopped execution controls and placed the Host environment and stop outcome directly below the candidate in Create Release.
The build-only state and observed report remained distinguishable in the same modal.

| State | What to inspect |
| --- | --- |
| Build only | The candidate can be selected before any test report is available. |
| Completed test | The Hardware workspace shows confirmed release and where the report can be included. |
| Release review | The modal attaches the emulated report to the candidate and shows the observed stop outcome. |
| Release saved | The saved ZIP and its Finder action are available over the stopped workspace. |

The ZIP's report matched the authenticated CLI response and its candidate ID matched the sealed executable, manifest and lockfile.
The GPIO binding checksum matched the file used by the guest and the archive omitted the file itself.
All 84 recorded file sizes and SHA-256 digests verified.
Repackaging the sealed candidate with the CLI preserved the same report bytes.
Studio and the guest were closed after testing.

### Mixed GPIO and RS485 hardware candidate

The native macOS review used an authored mixed candidate and an enrolled Ubuntu ARM64 guest with an emulated UART and GPIO controller.
Jetson Orin Nano identifies the build target.
The initial assembly screen showed the scratch fixture's two unjoined mechanical groups, and the source remained valid for Hardware Build.
The original candidate summary omitted RS485, and the first compact preparation banner named GPIO alone.
The update presents every captured resource kind and describes the authority of the prepared application.

| Workflow state | Light content size | Full-window observation |
| --- | --- | --- |
| Offline before build | 1440 × 900 | Build Candidate is primary and works while disconnected. The Development Host connection fields remain available. |
| Built locally | 1440 × 900 | The target, authored System Host, two GPIO requirements and one RS485 bus are legible in the candidate summary. A short status gives the connection needed to transfer. |
| Connected before transfer | 1280 × 800 | The guest's OS and address sit in the Development Host section. The candidate still says Built locally, and Transfer Candidate becomes primary. |
| Stored on Host after a prior Stop | 1024 × 640 | Scrolling reveals the primary Check Packages button, while the prior release confirmation stays pinned. The current candidate's stored status is neutral and its details stay collapsed. |
| Ready and disarmed | 1024 × 640 | The pinned strip says Driver I/O is disabled. The candidate requirements, Run Timed Test, and Release Preparation fit above the scroll edge. |
| Inspecting authorization | 1024 × 640 | The inline form keeps the disarmed state in view. Supervised is selected and the explicit activation and Cancel buttons fit beside each other. |

Studio built, transferred, checked packages and prepared the mixed candidate.
The authorization form was cancelled before activation.
The guest confirmed resource release after the workstation request, and the review app and guest closed.

### Hardware execution authority follow-up

This focused review covers HW-01 through HW-04 and HW-08 from the follow-up Design Workflow Review.
Each image contains the whole native Studio window at 100% scale, including the project chrome, active workspace, confirmation controls and status bar.
The two disposable Ubuntu ARM64 Development Hosts used emulated GPIO and authenticated loopback connections.
Jetson Orin Nano identifies the selected build target.

| Workflow state | Content size | Full-window observation |
| --- | --- | --- |
| Prepared and disarmed | 1440 × 900 | The compact strip identifies the connected Host and says GPIO is disabled. Run Timed Test precedes the secondary Release Preparation action. |
| Supervised confirmation | 1280 × 800 | The disarmed state remains visible in context. The mode explanation, duration, explicit activation and Cancel fit together. Release Preparation is available after exiting confirmation. |
| Active and staged | 1280 × 800 | The supervision mode and countdown form one group beside the Host identity. Stop remains at the trailing edge. The neutral receipt says Staged for delivery, while the Command editor remains usable. |
| Stop requested | 1024 × 640 | The disabled Stopping control and waiting message remain together. The Controller is visible below with the empty Execution heading removed. |
| Requested Stop confirmed | 1024 × 640 | The strip confirms resource release and names the reason. Simulation is enabled and count details remain collapsed. |
| Disconnected while scrolling | 1024 × 640 | The error strip and disabled Stop stay fixed above the scroll region. The previous report, Host address, cached candidate location and package check read as historical. Send Command is disabled. |
| Reconnected after expiry | 1024 × 640 | The authenticated Host report replaces the red warning with confirmed release and the reason Supervision expired. The technical detail and last staged receipt remain available. |
| Command staged before a callback fault | 1280 × 800 | The staged receipt stays neutral when the Controller rejects the command during execution. Fault acknowledgement and the failure diagnostic occupy the Execution section. |

The first readiness capture exposed a strip that used nearly half the available height.
The revised strip sizes to its content, and the compact-width check leaves room for both workspace columns.
The first active and disconnected captures exposed run-together labels, so the final strip separates the execution facts from the Host identity and simplifies the cached candidate wording.
The Stop retest confirms the redundant heading is gone while the request is pending.

Studio built, transferred and prepared the GPIO bench through the ordinary Project workflow.
The Host supplied the remaining time from its execution clock, and the local countdown continued between status reports.
A 700 ms continuous On command drove the emulated GPIO line high and then back to its safe low value while the test remained active.
The separate Stop and supervision-expiry runs both recorded release of the line.
Studio unlocked Simulation after the Host confirmed release, and the review app and both guests were closed.

At the time of this capture, submitting a one-shot command to the bench Controller caused a callback fault because `latest` requires continuous delivery.
The port catalog then carried the Command kind and payload without a delivery declaration.
See [Command delivery from the Controller contract](#command-delivery-from-the-controller-contract) for the retest.
The later [physical Raspberry Pi bench](IMPLEMENTATION.md#raspberry-pi-led-and-button-bench-on-december-2) verified both LEDs and the button under supervision.

### Command delivery from the Controller contract

The December 2 retest for HW-NEW-01 used a disposable native Studio profile and an authenticated Ubuntu ARM64 Development Host with emulated GPIO.
The same Controller exposed `pulse` as a one-shot input and `set` as a continuous input.
Studio built, transferred, checked and prepared the candidate, then sent both commands during a supervised test.
Switching ports updated Delivery automatically, and each command received a staged receipt.
Studio confirmed resource release after Stop and closed the review app.

The full-window Light review at 1440 × 932 points showed that the delivery value sat above the label's baseline and too far below the command selector.
The form now places Delivery directly under Command and centers the value on the row.
The light payload field reads **Effect duration (ms)** and the validation message points to the incomplete fields.
The second full-window review confirmed the aligned form and the disabled Send Command action while the test was disarmed.

The CLI independently verified both modes in the authenticated catalog and the absence of a delivery field on the Event output.
The one-shot command produced one `pulse_received` Event with the test still active.
The continuous command drove emulated GPIO high and returned it to safe low with a 700 ms command lifetime and a 1400 ms requested light effect.
The test stayed active until the workstation requested Stop and the Host confirmed GPIO release.
The Light Strip and Differential Drive Scenarios also passed on the native simulation Host at seed 7.

### Clean-Project rover from the CLI

The macOS qualification started with a blank Project and installed a local tagged snapshot of the Library for reproducible reuse.
The CLI placed the pinned chassis, caster, camera, Jetson, and two DDSM115 motors, and made both motor adapters occurrences of one editable local Component.
The adapter retains a dimensioned rectangular Sketch with two circular cutouts and an 8 mm extrusion.
The CLI BOM counted two motor adapters and two motors, and both the STL and millimetre 3MF independently measured 85 × 53 × 8 mm.
The attachment-fit report found contact at the four bracket interfaces using collision geometry and reported 3.6 mm of collider interference at the Jetson mount.

The first full-window Design review showed that the expanded Connections list pushed the Component rows below the fold.
The Assembly Browser now shows Components first and starts with Connections collapsed.
The Develop review showed an unavailable radius with no way to choose the imported wheel's tread.
The settings Inspector now distinguishes read-only Library code from editable System settings, shows missing geometry directly, and lets the engineer select named cylinders for radius and center distance.
The native edit selected the inner shoulder, showed 46 mm, applied the change and reported 50.35 mm again after Undo.
At compact size, the original stacked region controls pushed Apply below the fold.
The region selectors now sit next to their labels, and the shorter measurement line keeps both Apply and Cancel visible.
The macOS review used full windows at 1440 × 900, 1280 × 800 and a 1024 × 640 compact work area.
Opening the bracket in context showed both 5.5 mm cutouts, labeled 85 × 53 mm dimensions, assembly reference geometry, and the separate Finish Sketch action.
Changing the width to 86 mm and finishing the Sketch regenerated the Solid in place.
Undo restored the named width parameter and the exact saved Sketch revision.

Workshop Rover assembly showing Components before collapsed Connections

Compact Develop Inspector measuring 373 mm between named tread regions

Bracket Sketch showing its editable profile and two bores over the installed wheel reference

Both Motion and Odometry resolved the selected rubber tread's 50.35 mm radius and the 373 mm distance between the placed tread centers.
The straight-drive Scenario commanded 0.25 m/s and deliberately required 0.600 m of travel in 800 ms.
Its JSON assertion reported 0.189 m of chassis displacement and 0.189 m of wheel odometry.
Changing the assertion to 0.175 m for the same command yielded passing reports at seeds 7 and 11 on managed Linux ARM64.
The reports identify the modeled rover's external simulation power.
This run used the grouped edit reference in the Workbench guide, so independent help-only qualification remains open.

#### Reviewing and correcting a measured attachment

The original full-window fit popup covered the Assembly Browser, and the 3.6 mm Jetson interference was a read-only result.
The fit button and its popup now sit in the clear viewport next to the Browser.
Results that need review offer **Inspect**, with the measurement and both endpoint names on separate lines.
The native workflow opened the exact Jetson connection, changed the parent Z offset from 34.4 to 38 mm, and applied the preview.
The compact review kept the fit button visible and reported seven contacts.
Undo restored the interference, and Studio was closed before the saved CLI edit.

Fit details with the Jetson interference and its Inspect action beside the Assembly Browser

1280 × 800 attachment Inspector showing the fixed parent and both offsets

Compact Studio after the Jetson adjustment, with seven contacts visible

The CLI read the authored parent and attached offsets from its fit report.
A grouped `set_attachment_offsets` dry run left the saved source unchanged, and an invalid rotation was rejected without writing.
The accepted edit changed only the Jetson occurrence pose and the corresponding connection offset.
The new fit report found all seven contacts using collision shapes, with no gaps or interference.
The corrected saved rover passed the same straight-drive Scenario at seeds 7 and 11.

#### Clearing build cache without changing Project dependencies

The original native dialog counted sparse builder images by their full logical size, showed two generated Rust packages as unrecognized, and interleaved settings reset with build-cache selection.
The revised dialog reports allocated disk space, identifies current generated packages and dependency-resolution entries, and puts settings behind a separate disclosure.
The introductory copy explains what the Project and active Runs retain.
The 1440 × 932 review showed the complete dialog in context, and at 1024 × 672 the contents scrolled independently of **Clear Cache** and **Cancel**.

Previous full-window cache dialog with an inflated total and unrecognized generated packages

Full-window cache dialog with allocated sizes, grouped cache entries, and settings collapsed

Compact full-window cache dialog with a scrollable list and fixed actions

The managed ARM64 indicator Build and Scenario run wrote separate effective Cargo locks into the Project.
After deleting the isolated build-cache directory, Studio rebuilt the application through **Develop → Build → Build Simulation**, and the CLI Scenario passed again at seed 7.
Both exported locks matched the originals byte for byte.
The temporary simulation opened from Design also started and stopped in Studio.
The GPIO LED bench passed the managed ARMv7 hardware check and produced both hardware and simulation executables.
Its hardware-check, hardware-build, and simulation locks remained distinct, and the two exported application locks matched their corresponding Project files.
The ARMv7 review was compile-only.

#### Discovering attachment endpoints from the CLI

A fresh Bracket Course Rover Project was assembled from two occurrences of one editable CAD bracket and Components from a locally tagged copy of the built-in Library.
The default Library fetch returned “Repository not found,” so this review used the supported local repository input and an isolated Library cache.
The grouped schema and command help were enough to create an 85 × 53 mm bracket with two 5.5 mm cutouts, extrude it to 8 mm, and place the bracket occurrences.
At that point `system validate` rejected six disconnected physical groups before returning attachment endpoints.
`system inspect` now lists the saved occurrences, usable Solid and Mount endpoint strings, poses, Host choices and assembly diagnostics without requiring an assembled System.
The CLI used the reported endpoints in the four bracket and motor attachments and the computer attachment, then passed validation.

The fit report found four contacts and 5.5 mm of computer interference.
Studio received a live CLI edit to correct the computer offset, and the engineer could Undo and Redo the same edit before saving it with the reviewed save token.
The saved fit report counted five contacts, with zero gaps or interference.
The BOM counted two copies of the shared bracket, and the CLI exported one bracket as a printable 3MF.
The full-window review showed that expanding both Browser groups puts some connections below the fold.
The capture keeps Components collapsed so all five connections are visible next to the rover.

Full macOS Studio window showing the CLI-authored rover and all five reviewed connections

The Scenario stage added a passive caster and bound Motion to the named tread cylinders, which resolved a 50.35 mm radius and a 389 mm track width.
The CLI discovered the typed drive ports, while identifying Motion's required settings and authoring the test program still used the Behavior source and an existing Scenario program as references.
The 800 ms straight-drive trial intentionally failed at a 600 mm threshold and reported 189 mm of forward chassis displacement.
At a 175 mm threshold it passed at seeds 7 and 11 with the same measured displacement.
Generated help now tells authors how to attach the Rust program and rerun a failed seed.

#### Discovering Behavior settings and starting a Scenario test

The initial CLI replay needed to read the Motion source to find its required settings and copy an existing Rust program to start the Scenario.
`behavior settings describe` now reads the saved Behavior's declaration in the managed builder and returns field names, types, units, defaults, and required fields.
The Motion review reported required `wheel_radius` and `track_width` in metres and the default wheel speed limit of 20 rad/s.
`project create-scenario --with-test` wrote the program, Scene, Scenario and Project declaration together.
The unedited starter returned **Unfinished** at seed 7.
Replacing it with a named chassis-height assertion from the starter guide yielded **Passed** at seeds 7 and 11.
The check uses simulated ground truth and ran on the existing Bracket Course Rover.

The native **Add Test → Create Test** flow attached the same Rust starter, and its generated source matched the CLI starter byte for byte before editing.
The full-window review removed a section heading that did not describe the fields in the creation form and replaced the helper text with the starter's actual run result and guide.
Both fields, the guide text, and the two actions were visible at 1024 × 672.
The test files remained available after saving the Scenario and closing Studio.

Compact full-window Studio review showing the revised New Test dialog

#### Replaying the complete CLI drive workflow

The Trail Rover replay started from a blank Project and the installed local Library snapshot.
Generated help, the grouped schema and JSON reports supplied the commands and values for the replay.
The workspace used fresh definitions and edits without consulting the earlier rover's authored source or edit files.
The CLI created a 74 × 58 mm wheel plate with two 5 mm cutouts and a 6 mm extrusion, then placed two occurrences of that editable definition.
The new System inspection returned the attachment endpoints before the parts were connected.
The fit report identified 1 mm of computer interference, and a revision-checked offset correction produced six contacts with zero gaps or interference.
Four contacts covered the two plate-to-frame and two motor-to-plate connections.
The BOM counted two plates and two motors, and the CLI exported the plate to 3MF.

The managed Behavior description identified the two required geometry settings.
The wheel-region bindings resolved the 50.35 mm radius and the 385 mm track width.
The original System port report showed the label `Drive` with no public Controller address or Rust package identity.
The corrected report exposed `velocity_request`, the exact `phoxal_differential_api::Drive` declaration, its local Cargo manifest, and the units of both fields.
The Scenario used that dependency and the public `subject.velocity_request` link.
Adding the dependency also exposed that the starter used inline TOML tables, which Cargo could read but which rejected an appended dependency table.
The starter now uses standard Cargo tables that can be extended in place.
The fresh 800 ms straight-drive Scenario failed at the deliberate 650 mm threshold and reported 189 mm forward with about 1 mm of lateral drift.
It passed at seeds 7 and 11 after the threshold was corrected to 175 mm.

In the full Studio window, the in-context wheel reference filled much of the Sketch.
Keeping it visible showed the installed geometry during the edit, and turning it off made the original profile easier to read when verifying Undo.
Changing the width to 78 mm and finishing the Sketch rebuilt the Solid with both cutouts intact.
Undo restored 74 mm, both 5 mm cutouts, and the saved revision.

Full Studio window showing the 78 mm width and both cutouts over the installed wheel reference

Full Studio window after Undo, with the original 74 mm profile and the wheel reference hidden

#### Reusing Motion and Odometry across wheel models

The geared wheel assembly and DDSM115 hub assembly reference the same Motion and Odometry packages and run the same Rust Scenario.
The geared model derives a 70 mm radius and a 460 mm track width.
The hub model now derives a 50.35 mm radius from the left Rubber tread and measures a 433 mm track between both tread centres.
Motion's two hub settings were applied in the native Develop Inspector.
The matching Odometry settings were applied through a revision-checked CLI batch while Studio owned the Project.
The native Inspector showed the same measurements for both Behaviors, and the CLI saved the reviewed System revision.

The original track-width row displayed the same region name twice, leaving the two source occurrences ambiguous.
The revised Inspector shows each occurrence, Solid and region on its own line.
The Solid picker hover text also gives the full source name and address when the control truncates the selection.
**Reveal in Design** highlights both source wheels and keeps the relationship on one line when there is room.

Develop Inspector identifying the two Rubber tread sources of the 433 mm track measurement

Design reveal identifying both source wheels below the single-line track-width relationship

Both saved assemblies passed all seven shared Scenario checks at seeds 7 and 11.
The geared model traveled 223 mm with 221 mm of wheel odometry, and the hub model traveled 243 mm with 240 mm of wheel odometry.
The common Scenario also observed Encoder feedback, checked obstacle clearance, turned in place, and commanded a stop.
These results describe the managed simulation.
The first folder run found only `scenario.xml`.
Folder discovery now also includes named files such as `hub.scenario.xml`, so both models can run together from the example directory.

#### Robot V1 and Mobile collector wheel geometry

Robot V1 and Mobile collector both derive Motion and Odometry settings from the installed DDSM115 **Rubber tread** regions. [Robot V1](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/robot-v1/README.md#runtime-and-power) · [Mobile collector](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/systems/robots/mobile-collector/README.md)
The left tread resolves to a 50.35 mm radius.
The distance between the left and right tread centers resolves to 373 mm.
The CLI inspection confirms identical references and resolved values for Motion and Odometry in both Systems.
All five Robot V1 Scenarios and all three Mobile collector Scenarios passed with the geometry links at managed seeds 1 and 7.

The original **Manual value** choice opened an empty input.
It now starts with the measured length in the validated setting's Project units.
The editor suppresses numerical residue in the displayed measurement and preserves its canonical value when the text is left untouched.
Native Apply stored the manual value in an editable draft, and Undo restored the tread center binding.
In an editable test copy, a single CLI edit batch applied trial settings of 50 mm and 376 mm to both Behaviors, and a second batch restored their geometry links.
Those trial numbers were chosen to exercise the override and have no hardware measurement behind them.

| Full Studio window | Observation |
| --- | --- |
| Linked wheel measurements | Develop names the two individual tread references and shows the radius and track width. |
| Compact manual setting | The track-width field starts at 373 mm, with Apply and Cancel visible. |

The Graph fit at minimum width loses some node captions while keeping the selected ports visible.
Table gives the Behaviors and connections readable names at that width.
The [next graph review](#develop-graph-layout-and-direction) covers dense routing and direction for DEV-11 and DEV-12.

#### Develop graph layout and direction

The original Mobile collector fit at compact width showed 28% zoom with every node title hidden.
Drivers were stacked along the left edge, and several forward connections used the same lower routing area as feedback.
With the updated layout, Collection leads into Depth-guided drive and Motion, and the wheel Drivers lead into Odometry.
The compact overview fits at 38% with node titles visible.
Long forward routes use direct curves if they clear intermediate nodes.
Return routes retain their own paths, and an arrowhead follows the direction of each sufficiently long visible software connection.
Dashed Controller mappings use a quieter colour than the selected connection.

Selecting the Odometry return initially opened the Inspector over the source node.
After the framing correction, both Odometry and Collection remain visible and their ports are labelled beside the selected route.
The Inspector identifies Odometry's `estimate` as the output and Collection's `odometry` as the input.
Graph and Table retain that selection without changing the saved System.

| Full Studio window | Observation |
| --- | --- |
| Collector overview | The complete compact graph shows the command flow, return paths and dashed public mappings. |
| Selected return | The return arrow points from Odometry toward Collection, with both ends visible when the Inspector opens. |
| Collector with both panels | At 1280 × 800, the Development Browser, labeled return path and Inspector fit in the same window. |
| Robot V1 graph | The compact drive graph keeps the main left-to-right connection sequence and wheel Drivers visible. |

#### Develop Inspector settings and validation

The original compact Inspector listed ports above the settings and put a generic read-only label next to an active Driver settings action.
The revised Inspector identifies the implementation package separately from the settings owned by the System.
Operating settings stay near the top, and **Ports** opens the selected node's contracts on demand.
**System validation** opens the existing report while leaving the selected node in place.

| Full Studio window | Observation |
| --- | --- |
| Linked Behavior and System settings | Motion's linked package and editable wheel geometry settings both fit at compact width. |
| Linked Driver and validation | The linked Component is read-only. Driver settings and the open System validation report remain available while Left DDSM115 stays selected. |
| Driver occurrence override | The editable right occurrence shows its System edit scope, the Rust delay default and the Component timeout default. |

In the disposable Driver bench, saving a 0.35 s delay changed only the right occurrence's System override.
The shared Component XML and Rust package matched their original files.
Undo and Save restored the original 0.25 s setting.
The Library inspection check verifies that a read-only System offers **View settings** and identifies its Library implementation.

#### Controlling a running Scene through public ports

In Studio, Play opened the managed free simulation for the geared rover Scene.
The CLI staged a continuous command to the exported `rover.drive` port for 500 logical milliseconds.
The chassis moved approximately 150 mm, and `rover.odometry` reported about 0.15 m/s during the command.
The same Run rejected a private Behavior address and a string in a numeric command field.
An explicit zero command was staged before pausing the rover.

The light panel Scene exercised an executable Controller on the same managed Linux path.
The staging receipt gave a 500 ms logical validity window for a 100 ms light effect.
The State and first Event returned the same JSON payload and publication time.
The second Event read was empty.
Filtering diagnostics by `strip.set` showed the public address, target program port, Host, and stamped JSON payload.
After pausing, a read with the old revision failed as stale and a read with the current revision asked for a running Scene.

The whole-window review found that **Capture current** looked like an action alongside the playback controls.
**Using current setup** makes the read-only status clear and leaves the simulation clock and transport controls in their existing positions.

Full Studio window with the light panel free simulation running and its current setup status visible

#### Confirming independent Rust payloads in a saved Project

A local Light panel Project used a Controller output of `PanelLightRequest` and an emitter input of the SDK's `SetLight`.
Both types represent an on/off request and an effect duration in milliseconds.
In Develop, **Review Selected Input** showed the shared `Command {effect_ms: u32, on: bool}` schema before enabling **Confirm and Connect**.
The original review repeated the endpoint addresses and showed the generic folders `controller` and `driver` where the two different Rust types mattered most.
The revised Inspector shows both type paths and Cargo package versions alongside links to inspect each endpoint's source.
At 1024 × 640 logical points, the initial review hid the actions below the details.
The form now scrolls independently of **Confirm Connection** and **Cancel**.
At the minimum size, the original type names and shared schema remained readable after scrolling, and reconfirming the same endpoints closed the form with the saved connection intact.

Full Studio window showing the distinct Controller and emitter Rust types and their matching wire schema

Compact full-window review after scrolling to the shared wire schema with Confirm Connection and Cancel still visible

After confirming and saving, the System XML held one connection with its compiler confirmation.
The saved Scene was reopened and started with **Play** in Studio.
The CLI staged a 650 ms light effect through `strip.set` and observed the Controller's separate typed message on the confirmed connection.
The center emitter reported zero output before the command.
At the paused 4.020 s boundary, the left, center and right emitters all reported a requested state of 1 and emitted output of 1.

### Installed Library snapshot and Project copy

Studio installed the standalone Library candidate at `741c491df9feb9c0f8b9f60ce78bc9318c3ec76e` into an empty cache.
The CLI validated all 85 indexed definitions.
In Studio, **Library → Systems → Phoxal Robot V1** showed the rendered model and its engineering details before starting the copy.
**Create Project from System** showed the exact candidate release and all five saved Scenarios in the review.
The original copy failed because two obstacle Scenarios used the same Rust program.
The reviewed project now copies that program once and preserves both Scenario declarations.
The saved Project opened in System Assembly with the robot model visible and passed CLI validation with its original Library pin.

Full Studio window showing the installed Library and the Phoxal Robot V1 model preview

Full Studio window showing the Project copy review, its five Scenarios and the exact Library release

Full Studio window showing the editable Robot V1 Project in System Assembly

In Scenario Basics, **Manage materials → Presets → Asphalt - Wet** loaded the installed Library's preset into a local Scene draft.
The original panel clipped friction and restitution below the visible area.
The final panel uses more of the model viewport while keeping **Apply** and **Cancel** visible above the simulation controls.
The saved Scene contained the preset's 2,300 kg/m³ density, 0.35 friction and zero restitution.

Full Studio window showing the selected Library preset, all material property inputs and Apply

### Bundled Library from a standalone Studio checkout

Built the macOS app from a Studio-only checkout with Library tag `v0.1.0` and the candidate commit `741c491df9feb9c0f8b9f60ce78bc9318c3ec76e`.
The bundled source matched the independently installed candidate byte for byte.
With an empty user Library cache, the bundled CLI listed all 85 definitions and copied Phoxal Robot V1 into an editable Project with all five Scenarios.
The complete Project validated against the same exact pin.

The first native browser review showed the Library version only after beginning a Project copy.
The browser now shows the active version in its header next to the Project name, and provenance distinguishes bundled and installed sources.
At 1440 × 900, the header and search stayed visible alongside the results and footer.
At 1280 × 800 and at the compact window size, the version, selected Robot V1 row, rendered preview, and Project actions all fit without scrolling the main window.
The catalog's separate results and details panes scroll as needed.
The test instance closed with its user Library cache still empty.

Full Studio window showing the bundled Library version, Robot V1 preview and project actions

Full compact Studio window showing the Library version and complete action row

### Occurrence actions and linked Design context

Opened the pinned Phoxal Robot V1 Project and selected **Left DDSM115** in the Assembly Browser.
At the compact size, the original scroll body clipped **Open Component** against its footer.
The final Inspector shows **Open Component** and **Make Unique…** immediately below the occurrence name, with the provenance and relationships farther down.
**Remove** and **Done** remain visible in the footer.
Hiding and restoring the Browser retained the occurrence, the Inspector and the model framing.

Full compact Studio window showing the occurrence name and both source actions

Full compact Studio window showing the model and retained Inspector with the Assembly Browser hidden

**Open Component** switched to Component Design from the visible action.
At the compact size and both desktop sizes, the component name and **Read-only** are visible with the Design modes.
The compact layout keeps the leaf definition name in the breadcrumb and elides its ancestors.
In the wider view, selecting **Wheel rotation** showed the rotational Joint beside the highlighted Solid, clear of the Browser and Inspector.
Both Project and System XML matched the test inputs after closing Studio.

Full compact Studio window showing the linked Waveshare DDSM115 definition with its Read-only context

Full desktop Studio window showing the selected wheel Joint and its Inspector beside the highlighted geometry

### Test targets, timing and resource assignments

In the compact Scenario Basics window, the keyboard-focused Scene and the open Scenario originally shared the same blue fill in the target picker.
The open target now carries a **Current** label, and the two Scenes with the same title show their filenames.

Full compact Studio window showing the current Scenario and the independently focused Scene

In Timing bench, the blocked Play action opened sampling feedback.
Selecting **Bench distance** opened its **Delivery delay** field in Component Design with the expected 4 ms simulation step beside the suggested value.
The draft originally appeared as **Unsaved changes** while the source still had its original 1 ms value.
The Design toolbar now shows **Draft edits** and the Inspector shows **Unapplied changes** until Apply.
After Apply, the application header shows **Unsaved changes**.
The scratch Component still contained `delay_ns="1000000"` after Apply and contained `delay_ns="0"` after Save.

Full compact Studio window showing the suggested timing fix in an unapplied draft

Full compact Studio window showing the applied source awaiting Save

In Develop, **System resources** routed charging storage to the authored **Chassis / Socket** and kept System Host setup as a separate task.
The connected charging dialog originally repeated the removal choice and clipped the following controls.
The revised dialog shows the selected Battery, its rating, and a single **Remove connection** action in the footer.
On the disposable System, Save recorded the exact `chassis.storage` to `battery0.storage` assignment.

Full Studio window showing the connected Battery and the charging dialog footer

Quitting the scratch System with a pending source change originally clipped the confirmation actions at the bottom of the native dialog.
The revised dialog shows the explanation and all three actions.
The test instance closed after **Don't save**, and the scratch System retained its saved Battery assignment.

Full Studio window showing the complete native Save changes confirmation

### Attachment framing and Design drafts

Selecting an existing Attachment originally narrowed the viewport and left the parent Solid partly beneath the Assembly Browser.
The anchored Attachment Inspector uses the Design panel width and gives its offset fields the full available height.
At 1440 × 900 and 1280 × 800, both Solids and both sets of offsets fit.
At the minimum window size, both Solids remained visible and dragging the Inspector scrollbar reached the attached offset while **Cancel** and **Apply** stayed in view.
Cancel restored the original contact setting, and both scratch XML files matched their original bytes after Studio closed.

Full desktop Studio window showing both endpoint Solids and both Attachment offsets

Full compact Studio window showing the scrolled Attachment Inspector with both Solids and both draft actions visible

The Assembly Browser found both occurrences of the reused Drive definition.
Selecting the right occurrence in those results opened its own Inspector.
A name draft on the left occurrence stayed in its Inspector when the right occurrence was selected, and Cancel opened the right occurrence without changing source.

In the Workshop Component, changing the Base width from 300 mm to 320 mm and selecting Arm kept the Base draft available for review.
Apply updated Base and opened the Arm Inspector.
Save wrote the new Base width to the scratch Component.

Full Studio window showing the Base dimension draft while Arm is the requested selection

In a disposable recovery fixture, **Recover** framed the restored Solid at its authored position and kept it clear of the Browser.
Opening the Solid showed the restored 180 mm draft separately from its applied source.
Closing without saving kept the original empty Component on disk.

Full Studio window showing the recovered Solid and its 180 mm dimension draft

### Controlled Rover from standalone Examples

Opened Controlled Rover from an Examples checkout without a sibling Library.
The Project resolved the Battery Reserve Behavior and the Rust test's shared types using its exact Library snapshot.
At 1280 × 800, **Run Test…** kept the scenario name, seed field and both run modes visible.
**Run in Viewport** completed all three assertions in 1.702 s of simulated time with the Scene's saved seed.
Expanding **Test results** kept the three check descriptions and the rover visible together.
The application closed after the test with no unsaved source.

![Full Studio window showing the rover and all three passing Scenario assertions](images/design-review-2026-12-03-standalone-examples/controlled-rover.jpg)

### Follow-up evidence requests

The 11 requests below come from the checklist embedded in the follow-up Design Workflow Review.

| Journey | Requested native capture | Status |
| --- | --- | --- |
| Precise drawing | Enter 100 × 60 mm during rectangle drawing. Show the active drawing preview and finished Sketch. | [Captured](#exact-dimensions-during-drawing) |
| Constraint preservation | Change a dimension on a bracket with two equally sized holes and show the preserved relationships. | [Captured](#equal-diameters-on-a-two-hole-bracket) |
| Geometry selection | Select two internal circles, then an exterior edge. Show the matching Palette contents. | [Captured](#geometry-selection-and-contextual-properties) |
| Profile ambiguity | Draw an inner circle inside an already-extruded profile. Show the resulting regions and the subsequent Cut. | [Captured](#a-nested-circle-on-an-already-extruded-plate) |
| Multi-Solid CAD | Show two adjacent Solids and apply Cut or Fillet to one. Capture the target, preview and resulting Timeline. | [Captured](#feature-task-panels-and-a-two-solid-cut) |
| In-context Component Design | Edit a motor bracket while its installed motor and chassis appear as translucent references. | [Captured](#editing-a-bracket-in-the-installed-assembly) |
| Mechanical assembly | Import a STEP motor, align multiple Components and attach the motor with explicit Mounts. | [Captured](#step-motor-plane-alignment-and-named-mounts) |
| Develop | Show Software Graph and Table, the Behavior Inspector, a geometry-linked setting and physical Host connectivity. | [Captured](#develop-software-composition-and-authored-host-wiring) |
| Simulation | Show a running camera-enabled robot with sensor observations, plots and test results. | [Captured](#live-camera-simulation-plots-and-scenario-results) |
| Hardware Test | Show ready, authorized, stop-requested, confirmed-stopped and connection-lost states. Identify emulated and physical execution. | [Captured with an emulated Host](#hardware-test-on-an-emulated-development-host). The [physical Raspberry Pi bench](IMPLEMENTATION.md#raspberry-pi-led-and-button-bench-on-december-2) verified the LEDs and button. |
| Project lifecycle | Show Welcome, Library Browser, BOM and Create Release. | [Captured](#project-lifecycle-from-welcome-to-release) |

### Library from the standalone Apple silicon app

In a fresh Studio profile with an empty user Library cache, **Browse Library** opened the bundled Library `v0.1.0`.
Selecting **Components** and the ESP32-DevKitC V4 showed the rendered model, Computing Host capability and authored mass.
At 1280 × 800, the list and details scrolled independently, the selection and release were visible together, and **Open Read-only** remained anchored in the footer.
The app was closed after review.

![The standalone Studio app showing a selected Component and its model preview](images/standalone-studio/library.jpg)

### CAD from the extracted macOS bundle

The local Apple silicon package opened a schema 1 CAD plate with the STEP worker and Open Cascade libraries supplied by the app.
The release package check also rebuilt the same box operation and produced a STEP file.
At 1280 × 800 and 1024 × 640, the selected Solid stayed fully visible between the Component Browser and Inspector, the Box stayed visible in the Timeline, and the Inspector and available Solid tools remained reachable.
At minimum size, Pattern and Mirror moved into **More tools** and the Timeline title remained legible after resize.
The Studio instance was closed after review.
These captures used a locally built release-profile ZIP on macOS 26.6.2.
The same extracted ZIP passed the three Controlled Rover assertions at seed 7 using the managed Linux environment provisioned for package qualification.

![The CAD plate displayed in the Studio window after unzipping the local package](images/standalone-studio/packaged-cad.jpg)

### Sketch dimensions beside the Component Browser

In the native 1280 × 800 window, a rectangle drawn beside the Component Browser initially showed its `10.445 mm` height as `0.445 mm` because the Browser covered the first digit.
Repeating the same drawing after the layout fix kept the whole height label clear of the Browser.
Double-clicking the label opened an inline editor entirely inside the visible canvas.
Entering `12 mm` updated the rectangle, its height label and the Sketch Palette.
The scratch Sketch was canceled and the app closed after review.

![Full Studio window showing the complete height label beside the Component Browser](images/standalone-studio/sketch-dimension.jpg)

![Full Studio window showing the inline height editor clear of the Component Browser](images/standalone-studio/sketch-dimension-editor.jpg)

### Moving Sketch boundaries by their centers

At 1280 × 800, dragging the standalone circle moved its center from `(49, 10)` to `(62.4, 19.9)` mm with a constant 26 mm diameter.
Dragging the rectangular boundary changed its center X from −15 to −9.3 mm while the cutouts kept their positions in the Sketch.
Dragging the first cutout diagonally changed X while Y continued to follow `bore_row`, and a canvas notice explained why Y stayed fixed.
Finish Sketch and Save retained both coordinate expressions and all three circle diameters in the valid source.
In the reopened 1024 × 640 window, a drag toward the other cutout was blocked with a clearance message while the Sketch Palette kept both center fields visible above Remove Cutout.
The saved shapes fitted between the panels when the Sketch reopened.
In a second fixture, dragging a center shared by an exterior rectangle and a circular cutout moved the inner boundary.
The second fixture was left unchanged on disk and the isolated app closed after each review.

![Full Studio window showing the moved exterior circle and its center fields](images/standalone-studio/sketch-circle-center.jpg)

![Compact full Studio window showing blocked cutout overlap and both center fields](images/standalone-studio/sketch-cutout-clearance.jpg)

### Dragging points on polygon and contour cutouts

The native review edited a rectangular plate with one polygon cutout and one rounded contour cutout.
Dragging a polygon vertex changed the selected point and its measured edge lengths.
Dragging the rounded cutout’s through point changed X while Y remained 21 mm and linked to `arc_height`.
Finish Sketch and Save retained the expression and the contour’s horizontal edge relationship in the valid source.
The reopened Sketch kept the outer plate and other cutout visually quiet when the arc point was selected.
The unsaved follow-up edit was canceled, and Studio closed after review.

![Full Studio window showing the selected rounded cutout, its through point and the locked Y coordinate](images/standalone-studio/sketch-cutout-point.jpg)

### Alpha archive without Apple notarization

The local release-profile ZIP passed the checksum, nested signature and extracted bundle checks on Apple silicon.
The extracted application resolved its bundled Library from an empty user cache and exported the exact STEP test plate.
Its CLI ran Controlled Rover at seed 7 through managed Linux and passed all three assertions.
The visual cutout review also used the extracted application.
The browser-downloaded first-launch approval is a separate manual check.

### Provisioning native Raspberry Pi packages

The saved Light panel requested the libusb development package and the Lua runtime, both absent from the pinned Raspberry Pi OS disk.
The packaged Studio CLI resolved ARMHF `libusb-1.0-0-dev` at `2:1.0.28-1` and `liblua5.4-0` at `5.4.7-1` and recorded the SHA-256 of each archive.
The generated ARM hard-float application linked against `libusb-1.0.so.0` and `liblua5.4.so.0`.
The Controller initialized both libraries and the Scene ran 20 steps with no Host faults.
Removing the derived sysroot from the build cache retained the package selection in Studio state.
The next build recreated the same package manifest and produced byte-identical application and Cargo lock files.
The pinned image still matched its published SHA-256.
An unavailable libusb development version stopped before Cargo compilation and the diagnostic named the requested version.

The native **Develop → Build → Build Simulation** path reached **Current**.
The full Studio window shows the same Current status in Develop and Build Output.
The dialog fits over the workbench with the Host, ARM32 build profile, Rust target, and Close action all visible.
The isolated Studio instance was closed after review.

![Full Studio window with the completed Raspberry Pi build and its ARM32 target](images/design-review-2026-12-04/pi-native-packages.jpg)

### Restoring Raspberry Pi package locks from a release

A release from the earlier build included the Raspberry Pi application and Cargo lockfile while the native package selection stayed in workstation state.
The updated CLI exported a standalone Build and verified that its release contained the exact libusb and Lua package lock inside the Project.
Editing that lock caused release verification to fail at its path.
Offering the earlier sealed Build with a changed Project lock also failed.

The extracted Project rebuilt with an empty build cache and no workstation package selections.
It reused the already provisioned VM images.
The rebuild accepted the same archive hashes and the resulting application linked to both libraries.
A copy with a changed expected archive hash stopped before compilation, and the restored Scene ran for 20 steps with no Host faults.
A second release contained a Build and a Scenario with all three assertions passing.
Both artifacts recorded the same restored package lock, which appeared once in the ZIP.
The Scenario fixture used a libusb selector compatible with both Linux environments.
The Pi artifact still resolved and recorded the exact Raspbian archive.

The native **Create Release** review initially showed the SDK and Pi application with no indication that the package selection would be saved.
The selected Pi artifact now shows **Raspberry Pi OS package lock included** beneath its target.
The full window shows the release name, the new indicator and the enabled **Save Release…** action together.
Saving created a verified ZIP with the same package lock as the CLI release, and Studio closed after the review.

![Full Studio window with the package lock indicator for the selected Raspberry Pi artifact](images/design-review-2026-12-04/pi-release-package-lock.jpg)

### Restoring hardware build dependencies from a Raspberry Pi release

The original Hardware Build compiled an ARM32 USB probe and then rejected it because the derived sysroot differed from the pinned base image.
The updated build checks the base image revision independently of the resolved target libraries.
Hardware Check compiled the same Driver for the authored Raspberry Pi 2B target.
Hardware Build produced an EABI5 hard-float application linked to `libusb-1.0.so.0`.
The physical manifest lists `libusb-1.0-0` for the Development Host, and the sealed Build preserves the exact `libusb-1.0-0-dev=2:1.0.28-1` archive used for compilation.

A CLI release verified after extraction and carried the exact ARMHF package version and archive hash under the archived Project.
An empty build cache with no workstation package selections reproduced the saved package receipt and linked another ARM32 application against libusb.
The rebuilt executable had a different digest.
The pinned sysroot retained its expected SHA-256 after both builds.
Editing the archived package hash caused release verification to fail at the lock path, and the same change caused release creation from the earlier Build to fail before writing a ZIP.

In native Studio, **Test → Hardware → Build Candidate** completed while the Development Host was disconnected.
One retry recovered from an Apple Virtualization error during Cargo resolution.
The release review originally aligned artifact details with the checkbox, making the target, test report and package lock read as unrelated rows.
The details now start beneath the artifact name.
At 1440 × 932, 1280 × 800 and 1034 × 672, the selected Raspberry Pi target, the package lock and the absence of a hardware test report fit with **Save Release…** in the full Studio window.
The saved ZIP verified with the same package lock as the CLI release.
Studio closed after review.
This exercise covered compilation, packaging and restoration.

![Full desktop Studio window showing the selected Raspberry Pi hardware candidate and its saved package lock](images/design-review-2026-12-04/pi-hardware-release-desktop.jpg)

![Compact Studio window showing the same release details and Save Release action](images/design-review-2026-12-04/pi-hardware-release-compact.jpg)

### Target-specific native requirements in a Raspberry Pi Scenario

The previous Light panel Scenario compiled its ARM32 System and failed while preparing the ARM64 test program.
The shared Controller manifest sent the exact Raspberry Pi libusb version to Ubuntu, where that version was unavailable.

The same Light panel Project now declares a common libusb requirement and adds the Raspberry Pi version under the matching Cargo target table.
The CLI passed all three assertions and the verified release carried the System's exact ARMHF package archive alongside the independent ARM64 Scenario program.
A USB probe with environment-specific build and runtime declarations also produced a Raspberry Pi hardware candidate.
Its Project package lock recorded the pinned development archive, and both the Host requirements command and the candidate recorded only the runtime selector.

In native Studio, **Run in Viewport** reported Scenario preparation while keeping the saved world in view.
The expanded results panel showed **Passed · 3/3 checks**, the three assertions, and two resolved Controller commands alongside the captured geometry.
The capture details tooltip briefly covered the corner of the viewport after inspecting the test identity.
Returning focus to the results cleared the tooltip while keeping all three assertions in view.
Studio closed after review.

![Full Studio window showing the Raspberry Pi System and three passing Scenario assertions](images/design-review-2026-12-04/pi-target-package-scenario.jpg)

### Raspberry Pi headers and libraries in Cargo build scripts

The baseline Build prepared the libusb development package but stopped because `pkg-config` could not find a configured cross-compilation sysroot.
The updated Studio app prepared a fresh shared Linux builder, the Raspberry Pi cross-toolchain and the ARM32 simulation runtime.

The same Light panel Project used `pkg-config` to discover the exact Raspberry Pi libusb 1.0.28 development files.
A C probe compiled with the target header and required ARM hard-float compiler flags.
An independent Cargo build dependency inspected Ubuntu's ARM64 libusb while the System compiled against the Raspberry Pi sysroot.
The resulting ELF linked to `libusb-1.0.so.0` and `liblua5.4.so.0`.
A disposable copy without the target development declaration failed to find `libusb-1.0.pc` even though the ARM64 builder could find it.

The managed Scenario passed all three assertions and the extracted ZIP verified both the standalone Build and Scenario evidence.
Hardware Check and the sealed hardware Build also compiled a USB Provider that discovers libusb through `pkg-config`.
The physical manifest kept its declared runtime package, and this exercise used compilation without physical execution.

In native Studio, **Develop → Build → Build Simulation** completed.
The full-window Build Output review first showed the final freshness check and then **Current** in both the dialog and status bar.
The dialog showed the selected Raspberry Pi OS profile, Rust target, executable size and Close action together.
Studio closed after the completed-state review.

![Full Studio window showing the completed Raspberry Pi build with its ARM32 target](images/design-review-2026-12-04/pi-sysroot-c-build.jpg)

### Component Browser navigation for the RS PRO motor

The CLI-authored motor contains 28 Sketches, 12 Solids, 11 Joints and three Mounts.
Entering Component Design through the assembly originally filled the Browser with expanded Sketches.
The engineer could see the motor and CAD Timeline but had to scroll through the source Sketches to reach a Solid.
The Solid tab now opens with the Solids visible and the source Sketches folded.

The first compact Mechanics review showed the Joints group but its expanded rows still pushed the Mounts heading below the panel.
Mechanics now opens with the group headings visible.
At 1024 × 672 including the title bar in Light, opening Mounts and scrolling the Browser reached `mount-positive`.
Searching for `shaft-joint` found the Joint in its collapsed group.
Clearing Search revealed the selected Joint in the hierarchy and kept the motor visible between the Browser and Inspector.
In Dark, opening Sketches manually and switching tabs preserved that disclosure when returning to Solid.
At 1280 × 800, selecting Output shaft kept its Browser row, CAD Timeline and Inspector visible with the motor.

The focused offscreen check covers the initial groups, disclosure state per tab and automatic reveal of a selected source Sketch.
The native instances closed with the Project, System and Component checksums unchanged.

![Full desktop window showing the expanded Sketches that previously hid the motor's Solids](images/design-review-2026-12-04/motor-browser-before.jpg)

![Full Dark window with the output shaft selected in Solid Design](images/design-review-2026-12-04/motor-browser-solid.jpg)

![Compact Light window with Joints and Mounts visible in the Mechanics overview](images/design-review-2026-12-04/motor-browser-mechanics.jpg)

![Compact Light window showing the Joint revealed in the Browser and its Inspector open](images/design-review-2026-12-04/motor-browser-joint.jpg)

### Formatted CLI CAD batches in saved and live Projects

The expanded RS PRO 238-9721 motor request contains 106 engineering edits across the Component and System.
Its 42,478-byte compact JSON passed the previous dry-run, while the same request at 118,157 bytes with indentation exceeded the file limit.
The CLI now reads up to 1 MiB of JSON and bounds the parsed batch to 256 KiB when serialized without indentation.

The formatted request produced the same candidate revisions from a closed Project and an open Studio session.
Both dry-runs preserved the original source, and applying to the open Project left its files untouched until Save.
A separate 153,772-byte compact request reached revision validation in Studio and was rejected for its stale revision.
The saved motor validated, exported to STEP, and completed 40 passive simulation steps with 12 bodies and one moving joint.

Studio framed the first motor placement with the shaft and housing entirely in view and showed **Unsaved changes**.
One Undo restored the blank System and both original definition revisions, and one Redo restored the complete assembly.
Opening the **Components** disclosure showed the motor row alongside the model in the full window.
The revision-checked CLI Save cleared the unsaved indicator and wrote both definitions byte for byte as in the closed Project.
Studio closed after review.

![Full Studio window showing the saved motor authored from formatted CLI JSON](images/design-review-2026-12-04/motor-formatted-cli.jpg)

### First placement in the Assembly Browser

The formatted motor rehearsal framed the first CLI placement, but the Assembly Browser still hid the only Component row under a closed disclosure.
The empty **Components** heading now shows the count and add action without an inactive chevron.
After the first placement, the heading becomes an open disclosure and shows the occurrence.

At 1280 × 800 in Dark, applying the motor from the CLI revealed the row beside the fully framed geometry without selecting it.
Collapsing the populated group and applying a second placement updated the count to two and respected the collapse.
Reopening the group showed both rows, and Undo removed the second occurrence before restoring the blank assembly.

At 1024 × 672 including the title bar in Light, **Add to Components → Use Component from Project → Review placement → Place Component** selected the motor and revealed its row.
The full-window review showed the shaft and housing between the Browser and Inspector at both compact and desktop sizes, with the Inspector's Done action in view.
Both review instances closed after Undo restored the original source checksums.

![Dark assembly with an empty Components heading and an available add action](images/design-review-2026-12-04/assembly-first-placement-empty.jpg)

![Dark assembly with the first CLI motor visible in the Browser and viewport](images/design-review-2026-12-04/assembly-first-placement-dark.jpg)

![Compact Light assembly with the placed motor, selected Browser row and Inspector](images/design-review-2026-12-04/assembly-first-placement-light.jpg)

### Selected geometry and authored appearance

The compact Light baseline showed the selected motor as a blue housing with a muted yellow cap and a blue-gray shaft.
The revised Design selection uses the existing depth-tested display edges where available, keeping distinct colors for the steel can, yellow cap, bronze bearing and shaft.
At 1024 × 672 including the title bar in Light, the Browser, full motor and Inspector stayed visible in both **Shaded with Edges** and **Shaded**.
Clearing the selection in **Shaded** removed the blue accent while the motor retained its surface colors at the same camera framing.

The 1440 × 932 Dark assembly review kept the cap, face vents and bearing readable with the full motor selected.
At 1280 × 800 in Component Design, selecting **Output shaft** highlighted its visible rim and selected its Browser row, CAD Timeline and Inspector together.
The projection regression checks that an outlined Solid retains its material handle and that a sphere without display edges still shows a selection highlight.
Both review instances closed with the System and Component source checksums unchanged.

![Compact Light baseline showing the motor with the former selection fill](images/design-review-2026-12-04/selection-motor-before.jpg)

![Compact Light motor selected with blue edges and authored colors](images/design-review-2026-12-04/selection-motor-light.jpg)

![Dark desktop assembly with the motor selected and its authored colors visible](images/design-review-2026-12-04/selection-motor-dark.jpg)

### CLI measurement against a saved reference

The previous `cad measure` rejected an external reference even though Studio's Design workspace could measure against one interactively.
The CLI now accepts a saved Component or System for either witness and maps its local hit into the active definition using the supplied reference pose.
Each external witness names the reference root and owning definition revisions.

The CLI created a Project and an owned CAD plate with a 30 × 30 mm Sketch and an 8 mm extrusion.
An independent RS PRO motor System supplied the exact face of its vented front plate.
With the reference root at Z = 60 mm, the motor witness resolved to Z = 68.85 mm in the active Component and the saved gap measured 60.85 mm.
Applying a 12 mm extrusion in Studio moved the bracket witness to Z = 12 mm and measured 56.85 mm with the same motor witness before saving.
The CLI refused a non-unit rotation and left the Project files untouched.

The full-window review showed the selected plate, CAD Timeline and Geometry Inspector with the live draft visible.
Two captures of the settled Studio window around a repeated CLI measurement were byte-identical.
Undo restored the original measurement and the source checksums of both Projects matched their starting state.
Studio closed after review.

![Studio still focused on the bracket after measuring against the saved motor reference](images/design-review-2026-12-04/cli-reference-measurement.jpg)

### CLI Sketch plane from a saved reference

`cad plane` uses an exact planar-face ray and returns a custom Sketch plane in the active source frame.
The saved and live queries agreed on the RS PRO motor face, located at Z = 68.85 mm with an outward normal along +X in the adapter's coordinates.
The CLI passed that response directly into `upsert_cad_sketch` and added the 18 × 14 mm adapter with a 6 mm extrusion in one revision-checked batch.
An independent exact measurement confirmed 6 mm between the outer face and the original motor face.

The first full-window review showed the plate and Timeline but kept its row folded under **Solids**.
The revised Component Browser keeps the add action available while the group is empty and reveals the first Solid as soon as the batch applies.
The next review showed the row, the full plate and its Sketch and Extrude steps together.
One Undo removed both the Sketch and Solid, and one Redo restored the batch before the CLI saved only the adapter definition.

With the motor directory moved out of reach, the saved adapter validated, exported as 3MF, ran 40 passive simulation steps and reopened in Studio with its Sketch and Solid visible.
Studio closed after the review, and restoring the reference directory confirmed the motor sources were byte-for-byte unchanged.
The focused CAD regression also verified the plane basis across two rotations and rejected a curved surface.

![Full Studio window showing the first CLI-authored Solid and the motor face Sketch in the CAD Timeline](images/design-review-2026-12-04/cli-face-plane-adapter.jpg)

### Mobile Collector assembly from a blank Project

The CLI started with a blank Project and pinned individual definitions from Library v0.1.0 at commit `dc0f17f4ce0c8931cc29aa67d5244161389ddfd1`.
It authored 16 Component placements, 15 rigid attachments, six Behaviors, their settings and routes, seven Controller exports, four cables and the Jetson Host selection in one revision-checked batch.
The Collector requires its ordinary internal collisions disabled while preserving designated contacts such as the receiving tray sensor.
The previous CLI rejected that edit, so the shared edit schema now accepts both `authored` and `off`.

The dry run preserved both source files and reported the System revision subsequently produced by the saved and live edits.
In Studio, the full assembly framed beside the 16 Components and the mechanics menu showed **Disable internal collisions** selected.
One Undo removed the Components and restored **Use Joint and connection rules**.
One Redo restored the complete assembly, and the revision-checked CLI Save wrote only the System.
The saved XML matched the closed Project replay, System validation reported no assembly issues and the CLI exported the BOM.
Studio closed after review.

![Full Studio window showing the saved Mobile Collector and its internal collision policy](images/design-review-2026-12-04/collector-cli-collision-policy.jpg)

The CLI created a Scenario with an owned subject, selected the pinned pickup and delivery Scene, and connected the public command and four observation routes.
The Project reused the published Library's Rust check with the new subject address and declared its three Library Cargo dependencies through the exact Project pin.
Managed CLI execution passed ten assertions at seeds 1 and 7.
The native viewport run at seed 7 showed the same ten passes and the delivered puck in the receiving tray after 7.673 seconds of simulation time.
The checks confirmed physical contact before grip, 18.1 mm of rim clearance under load, and floor contact after release.
Framing the robot and expanding Test results made the delivered puck and the detailed verdict visible together.
This initial review found the collision policy below the scrollable Assembly Browser groups and the generated `subject` ID in captured Structure.
Studio closed after the result review.

![Full Studio results showing the CLI-authored Collector with the delivered puck and ten passing checks](images/design-review-2026-12-04/collector-cli-delivery.jpg)

### Collector Browser and Scenario capture

The original Assembly Browser required scrolling past the 16 Components and 15 Connections to reach the collision policy.
The control now sits below Search, outside the scrolling list.
The first compact review found the longer caption hid the current policy, so the control is labeled **Self-collision** and uses **Rules** or **Off**.

The original captured Structure showed the generated `subject` ID and labeled that row **Primary**.
The capture now displays the System's authored name with **Under test** on its own line.
An explicit occurrence label takes precedence, and the tooltip shows the occurrence ID used by Scenario code and the CLI.

The full-window review covered the Assembly Browser at 1440, 1280 and 1024 points.
At 1024 points, the collision status fit beside the control in both states.
Scrolling left the control in view, and Undo restored **Off** and cleared the unsaved indicator.
The native Scenario passed all ten checks again at seed 7.
The robot, delivered puck and verdict remained visible together at the compact width.
Structure shortened the long System name with an ellipsis, and selecting it showed the complete name in the captured Inspector.
The Project, System and Scenario source checksums remained identical, and Studio closed after review.

![Full Assembly Browser with the collision policy above the expanded Component group](images/design-review-2026-12-04/collector-browser-collision.jpg)

![Full native Scenario results with the named System under test and ten passing checks](images/design-review-2026-12-04/collector-named-scenario-result.jpg)

### Editable Library Component copies from the CLI

The CLI could place a linked Component or create a blank one, while editable Library copies required opening Studio.
`component copy --library-alias` now uses Studio's existing copy transaction for a saved Project that is closed in Studio.
The copy registers a fresh UID with the upstream UID and version and returns its editable definition path and revision.

The CLI copied the Collector arm and Rover chassis from the Collector Project's exact Library `v0.1.0` snapshot.
The Project registered the three arm members as exact Library references while keeping one new local Composite source.
In the local chassis copy, the CLI captured the top surface at `[190, 40, 32.5] mm`, authored a Mount at that point, and exported the placeholder chassis as 3MF.
Native Studio reopened the chassis, renamed the Mount to **Camera mounting datum**, and saved the new label in the copied definition.
The Composite copy opened in the Assembly Browser with all three linked members and both connections.
A second CLI copy attempt while Studio held the Project lease returned an ownership error and preserved the manifest.

Replacing the installed chassis was refused because its existing connections use Solid endpoints.
The Project's System and Scenario source checksums remained unchanged.
An offline regression copied a Composite using only the Project-local snapshot, verified its origin and exact member dependency, and checked that a missing alias left the manifest unchanged.

The first Project definitions menu clipped long names at the right edge.
The revised menu adds an ellipsis, retains the complete accessible label and exposes the name on hover.
At 1024 points, the checkmark and keyboard focus stayed visible, and pressing Down then Return opened the copied arm.
Studio closed after review.

![Full Studio window showing the editable Collector arm and its linked members](images/design-review-2026-12-04/collector-editable-arm-copy.jpg)

![Compact Studio window showing long Project definition names with an ellipsis](images/design-review-2026-12-04/collector-copy-menu.jpg)

### Installing the editable Collector chassis

The CLI reproduced the refusal to replace the linked chassis because the caster and other parts attach directly to its Solid.
Studio and the CLI now accept the editable copy when it retains the attached geometry and poses and carries the original Library UID and version.
An imported endpoint also requires identical asset bytes after the Project copy relocates its asset.
The CLI regression rejects changed geometry, a displaced endpoint, an unrelated source and modified imported bytes without writing the System.

The first native picker listed unrelated Library parts that could never pass this review.
The revised picker shows the current source, offers the editable copy and uses a compact window when it has one choice.
The initial viewport review covered the selected chassis at the compact window width.
The replacement review now shares the right-side layout and clear model framing used by the other Design inspectors.
At 1440 × 932, 1280 × 800 and 1024 × 672 including the title bar, the selected chassis, both source names and the review actions were visible together.
The short **Replace source** title fit beside the panel controls at the compact width.
Apply updated the Browser to show the owned Component.
Undo restored the Library occurrence, Redo reinstated the copy and Save wrote the same System XML as the grouped CLI.
Studio closed after the review.

The CLI dry run preserved the saved files and predicted the applied revision.
The saved System changed only the chassis source reference.
All 32 Solid poses and 15 attachment records matched the original System.
The Project-owned chassis retains the camera mounting datum and exported to 3MF.
The saved Collect and Deliver Scenario passed all ten checks at seed 7.

![Full desktop window showing the eligible editable copy in the replacement picker](images/design-review-2026-12-04/collector-replacement-picker.jpg)

![Full compact Studio window showing the selected chassis and its replacement review](images/design-review-2026-12-04/collector-replacement-compact.jpg)

### Reviewed GLB import and focused attachment fit

The CLI originally accepted a STEP base only.
It now reviews GLB bounds, source axes, scale, pose and mass before saving the Solid and the original asset bytes together.
Mesh imports share the native collision policy, and a mesh without derived volume can use validated manual mass, centre and inertia.
The optional clearcoat test preserves core material parameters and rejects that extension when declared required or misplaced.
The CLI regression rejects changed bytes, axes and mass at acceptance and confirms the existing STEP feature and export workflow.

An assembly brought into Studio through the CLI contained 17 collider gaps.
The initial fit overlay showed measurements for the entire assembly even after inspecting a single connection.
Inspecting a connection now focuses the viewport on its measurement while keeping the assembly total in the summary.
At 1440 × 932 and 1024 × 672 including the title bar, the selected gap, assembly and Inspector were visible together.
The fit review preserved the System and Component source checksums, and Studio closed afterward.

### Navigating with View open

On the original motor preview, a right-button drag over the open viewport left the camera in place while the View menu was open.
**Frame all** also dismissed the menu.
In the revised Studio, the same native drag orbited the camera with the complete menu visible at 1440 × 932.
**Frame all**, display changes, guide toggles and projection choices keep the View menu open.
At 1024 × 672, the scrollable menu stays below the View button.
End scrolls the focused **Frame all** row into view, and both right-drag orbit and middle-drag pan work alongside the open menu.
Escape dismisses the menu and restores focus to **View**.
The reviewed Project, System and Component source checksums matched after the test, and the review instance closed.

![Full desktop Studio window after orbiting the motor with View open](images/design-review-2026-12-04/view-menu-desktop-orbit.jpg)

![Full compact Studio window after panning with Frame all focused in the open View menu](images/design-review-2026-12-04/view-menu-compact-pan.jpg)

### Matching Design and Sketch toolbars

On the original Mounting plate, Solid used 22 px glyphs on tall labeled tiles and Sketch Editing used 18 px glyphs in a compact row.
The separate plane selection controls made it clear that the Sketch plane had to be chosen before drawing.
In Sketch Editing the blue Select control and the labeled finish and cancel actions made the active tool and the way back clear.
The size and spacing of the Solid and Mechanics icon rows needed to match the Sketch treatment more closely.

The revised Solid and Mechanics rows use 18 px outlined icons, 44 px buttons, 12 px captions and the same hover, focus and disabled treatment as Sketch Editing.
The custom CAD glyphs use the same stroke weight as the bundled outline icons.
The Mechanics ruler and Sketch Dimension share the same glyph, and menu chevrons have the same weight and shape.

| Native macOS view | Full window | Result |
| --- | --- | --- |
| Solid | 1440 × 932 | The smaller outlines align above the captions, and the dividers keep the command groups distinct. Disabled and enabled operations remain distinguishable. |
| Mechanics | 1280 × 832 | The Measure chevron opens its menu, and the first available operation receives keyboard focus. |
| Solid at minimum width | 1024 × 672 | The commands fit on one row, More tools lists Pattern and Mirror with the prerequisites for using them, and Escape returns focus to More tools. |
| Sketch Editing at minimum width | 1024 × 672 | Rectangle showed its blue active state and a prompt for the first corner. Two canvas clicks produced one closed profile, with its dimensions and the finish and cancel actions visible together. |

Finish Sketch enabled Extrude, and the labeled command opened its Task Panel.
After cancelling Extrude and undoing the Sketch, the review instance closed with the fixture checksum intact.

![Full desktop Solid workspace with the compact labeled CAD commands](images/design-review-2026-12-04/cad-icons-solid-desktop.jpg)

![Full Mechanics workspace with the Measure menu open](images/design-review-2026-12-04/cad-icons-mechanics.jpg)

![Full minimum-size Sketch workspace after drawing a rectangle](images/design-review-2026-12-04/cad-icons-sketch-compact.jpg)

### Editing the motor bench between simulations

The original Studio opened a source list with Save when switching from a running standalone Scene to Design.
The motor and placement controls disappeared, and the simulation kept running.
Scene Assembly now gives Design its own Scene Browser and authored viewport, with **Add to Scene** and **Open in Test** visible.
The transport pauses and keeps the previous capture in Test.

| Native macOS view | Full window | Result |
| --- | --- | --- |
| Scene Assembly | 1440 × 932 | The Design rail opened the motor bench and paused playback. The motor, Environment, Participants and Scene authoring controls remained visible together. |
| In-context Sketch | 1280 × 832 | The first implementation hid the motor during CAD. The revised view shows its translucent silhouette and the support profile, with Finish Sketch and the reference toggle in the header. |
| Return to Test | 1024 × 672 | The motor stayed in the previous paused capture. Unsaved changes and Setup changed identify the separate authored and captured states, with Restart with changes visible below the viewport. |
| Refreshed Test | 1024 × 672 | The new capture shows both the motor and the extruded Component at time zero. Using current setup confirms the capture, and Unsaved changes remains visible. |

A test run was started on a copy of the RS PRO 238-9721 fixed motor bench.
After switching to Design, a new Component was created through Add to Scene, sketched on XY, extruded, and finished into the same Scene.
The first restart reported that the source had changed during capture because it compared applied edits with the old disk revision.
The revised capture verifies the disk baseline separately from the captured revision.
**Restart with changes** then admitted the extruded Component without saving either the Scene or the new file.
Develop opened the new participant’s software context, and Test returned to the same paused capture.
Undo restored the original Scene, the reviewed source checksums matched, and the review copy closed.
The Project-backed copy also opened Design during preparation, admitted the capture paused, and returned directly from the motor’s authored Component to the same Test capture.
Its Project, Scene and Component checksums matched after review.

This evidence covers authoring and restarting a Scene with a new local participant.
The mechanical assembly, fixed housing attachment, and moving shaft attachment remain part of the full motor-bench acceptance workflow.

![Full desktop Design window with the authored motor bench](images/design-review-2026-12-04/scene-roundtrip-design.jpg)

![Full Component Sketch with translucent motor reference](images/design-review-2026-12-04/scene-roundtrip-sketch.jpg)

![Full compact Test window before restarting the retained run](images/design-review-2026-12-04/scene-roundtrip-stale.jpg)

![Full compact Test window using the new unsaved Component](images/design-review-2026-12-04/scene-roundtrip-refreshed.jpg)

## Assembling the motor bench and restarting Test

The native macOS review used a disposable copy of the RS PRO 238-9721 fixed motor bench with a prepared support and marked wheel at exact poses.
The earlier [Scene Design review](#editing-the-motor-bench-between-simulations) exercised in-context Sketch and Extrude.
This pass started with both accessory definitions already sized and placed.
In Design, Shift-clicking the three participant rows exposed **Create Assembly**.
The command opened the Component Assembly, where the normal attachment review connected the support to the steel can and the wheel to the output shaft.
The source of the purchased motor was byte-identical after saving the grouped Scene.

| Full-window review | Observation and change |
| --- | --- |
| [Select the motor, support and wheel](images/design-review-2026-12-04/scene-assembly-selection.jpg) | The three highlighted rows show which parts will be included. **Create Assembly** sits beside **Add to Scene**, and **Open in Test** stays at the right edge. |
| [Attachment review at 1440 × 932](images/design-review-2026-12-04/scene-assembly-attachment.jpg) | The initial Properties dock clipped the wheel. The review now frames the chosen shaft and wheel after the dock has taken its space. |
| [Same review at 1280 × 800](images/design-review-2026-12-04/scene-assembly-attachment-1280.jpg) | Both endpoints, the preview and the pinned Apply button remain visible together. |
| [Same review at the native minimum, 1024 × 672](images/design-review-2026-12-04/scene-assembly-attachment-1024.jpg) | The browser folds away to give the viewport and review room. The wheel, fit summary and primary action stay visible. |
| [Return to the paused capture](images/design-review-2026-12-04/scene-assembly-restart.jpg) | Test preserved the previous camera and paused capture after the radius edit. **Setup changed** and **Restart with changes** appear together next to playback. |
| [Wheel at rest](images/design-review-2026-12-04/scene-assembly-wheel-at-rest.jpg) and [after Grab](images/design-review-2026-12-04/scene-assembly-wheel-after-grab.jpg) | In the front view, the marker moved from below the hub to its left. The housing and blue support stayed in place. |

The first simulation ran with both rigid connections.
Switching to Design paused the capture, and **Open in Test** returned to it after the wheel radius was changed from 8 mm to 10 mm.
**Restart with changes** captured the larger wheel without a save and preserved the paused state.
After **Resume**, the restarted run reported **Using current setup**.
A tangential Grab on the wheel turned the shaft approximately 1.61 rad.
The run observations showed the shaft and wheel rotating together without measurable lateral drift, with zero speed for the housing and support.

A Project-backed copy repeated the wheel attachment, **Open in Test** and Play at the compact window size.
The Project ran with two connections from the applied source while Save remained available separately.
The focused offscreen Project test also groups a fixed Component and a newly authored unsaved Component, then recovers both staged sources before returning to Test.
### Building both bench accessories in one Studio session

The standalone review started with only the fixed RS PRO 238-9721 motor.
In one native macOS session, I ran the motor, switched to Design, sketched and extruded a support and wheel, and added a 2 mm through-hole to distinguish the wheel’s rotation.
Both parts were positioned and grouped with the motor before applying their rigid connections.
The support connected to the steel can and the wheel to the output shaft.
The wheel attachment review reported CAD contact without significant collision-shape overlap.

After the first restart, I opened the wheel’s driving sketch, changed its diameter from 16 mm to 20 mm, and restarted again.
Both new captures used applied source before the first Save.
The Run data panel reported that the resized wheel warranted a fresh attachment fit review, and the existing rigid connection remained active.
The original motor source was byte-identical after Save.

| Native full-window review | Observation and change |
| --- | --- |
| [Wheel hole placement](images/design-review-2026-12-04/scene-native-wheel-hole.jpg) | The solid wheel face is selectable inside the translucent motor reference. The panel names the next action and keeps diameter and entry side beside the preview. |
| [Wheel attachment](images/design-review-2026-12-04/scene-native-wheel-attachment.jpg) | The docked review keeps both endpoints in the viewport with the CAD contact result and the pinned Apply button. |

Two front-view drags on the CAD wheel produced no measurable angle change in this review.
A perspective drag moved the shaft approximately 54° on the same saved assembly.
The wheel and shaft had matching orientations after the drag, while the housing and support showed zero speed.
The Project-backed tests exercised the saved assembly and the scoped recovery path.
The [from-scratch Project review](#building-both-bench-accessories-in-a-project) repeats the full workflow inside a Project.

### Opening a captured occurrence directly in Design

In the standalone Scene, selecting the nested wheel opened Run data, but its previous authored setup action required stopping the simulation.
**Open in Design** now uses the selected occurrence’s authored definition inside the same session.
The shortcut paused the live simulation, opened the wheel, and returned via **Open in Test** to the same Run, generation and selected occurrence.
The Project-backed check also opened a selected Solid and kept it selected when returning to Test.
The focused regression confirms that removing an occurrence from the authored setup disables its captured shortcut.

| Native full-window review | Observation and change |
| --- | --- |
| [Run data at 1440 × 932](images/design-review-2026-12-04/scene-native-test-design-shortcut.jpg) | The running state, selected shaft wheel, new action and playback controls are visible together. The action stays above the scrolling signal details. |
| [Project Quick View at 1024 × 672](images/design-review-2026-12-04/scene-native-quick-view-design.jpg) | The action sits under the selected assembly’s name and leaves playback and the wheel visible. |
| [Authored Solid at 1280 × 800](images/design-review-2026-12-04/scene-native-authored-solid.jpg) | The wheel and witness hole are visible with its geometry inspector, the full assembly breadcrumb and **Open in Test**. The header confirms simulation is paused. |

### Building both bench accessories in a Project

The native macOS review opened a Project containing the motor-only Scene and started its capture.
Switching to Design paused the motor.
In one Studio session, I drew and extruded both new Components, cut a 2 mm witness hole in the wheel, and positioned both parts.
I grouped them with the motor and connected the support Solid to the steel can and the wheel Solid to the output shaft.
The second capture ran the assembled bench.
From its wheel in Run data, **Open in Design** paused that capture and opened the wheel’s authored definition.
Changing its sketch diameter from 16 mm to 20 mm made the old capture stale.
**Restart with changes** admitted the updated geometry as the third capture.

The Project manifest, Scene and original motor kept their initial checksums until after playback and the Grab check.
The shaft turned about 35° during a perspective drag on the rim, and the wheel followed it while the housing and support showed zero speed.
The 20 mm edit raised the expected attachment review notice and the two connections stayed active.
The only Save registered the three new Component definitions after the check.
The saved Scene passed source validation, and the motor checksum still matched.
Studio stopped playback and closed.

| Native full-window review | Observation |
| --- | --- |
| [Project wheel sketch](images/design-review-2026-12-04/scene-project-wheel-sketch.jpg) | The motor stays visible as a modeling reference while the wheel diameter, center and Finish Sketch action are visible. |
| [Project capture after the resize](images/design-review-2026-12-04/scene-project-wheel-restarted.jpg) | The Project, Scene and wheel are distinct. Playback reports the current setup, while unsaved changes and the attachment review notice remain visible. |
