# Studio Workbench design

The design refinement is complete, from the application shell and workspaces through shared interactions, architectural alignment and Chapter 08's migration and validation sequence.
This guide describes the agreed experience and identifies the controls available in the current app.
Chapter 04A confirms first-class parametric CAD and multi-element Align for v1, building on the AI Robot Design Workflow.
This document specifies the target shell and workspace workflows.
The persistent Project header and Activity Bar use the existing source workflows and the shared light and dark palettes.
Activity changes preserve the open source session and route to the currently applicable design, development and test views.
See the [design system](DESIGN_SYSTEM.md) for its shared visual and interaction rules and the [implementation plan](IMPLEMENTATION.md) for migration and qualification.

## Workspaces

| Activity | Primary work | Context |
| --- | --- | --- |
| Design | Design physical Components and assemble the System | Assembly Browser, 3D viewport, mechanical commands, selection-driven Inspector |
| Develop | Configure physical wiring and the Host, author Drivers and Behaviors, and connect typed ports | Software and hardware navigation, structured views or connection graph, build diagnostics |
| Test | Interact with a simulated Scene, run Scenarios, and test the current candidate on physical hardware | Separate simulation and hardware destinations, live work area, diagnostics, current results |

The Activity Bar selects one workspace at a time and preserves the open Project.
The main editor changes with the activity.
In an owned Project, moving from a Scenario to Design opens the last design target or the Project System.
Develop returns to its last source when available.
The source journal and Undo history are shared across all three workspaces.
Returning to Test restores the previously opened Scene or Scenario and any matching displayed capture, including its camera, object inspection and results.
On first entering Test, a Scene or Scenario chosen as the Project startup opens directly.
If the Project starts in a System, Component or Behavior, Test opens a list of the Project's declared Scenes and Scenarios.
In the Simulation command bar, open the current Scene or Scenario title to choose another Project test target.
The target list distinguishes Scenes and Scenarios and shows Project-relative paths when names repeat.
Selecting a target opens its setup without starting a Run.
Project commands, Library and Settings are global utilities.
Open a Project for its reusable resources even when it has no System.
When Design or Develop has no applicable source, **Open Project Resources…** offers creation inside the current Project.
Test reports when the Project has no declared Scenes or Scenarios.

## Application Shell

Use native window decorations and a persistent Application Header, Activity Bar and Status Bar.
The Command Bar, sidebars, main work area and Bottom Panel provide workspace context.
Use logical pixels for the following sizing.

| Region | Placement and baseline size | Responsibilities |
| --- | --- | --- |
| Application Header | Full width at top, 44 px high, 12 px horizontal padding, 28 px controls | Project identity and dirty state, Undo and Redo, Library, Settings, active execution status |
| Activity Bar | Persistent left column, 76 px wide, 64 px items | Design, Develop and Test with icons and text, 4 px item spacing, 3 px leading selected marker |
| Command Bar | Below the Header and beside Activity Bar, 56 px high | Contextual groups, persistent tool states, grouped overflow at narrow widths |
| Primary Sidebar | 248 px default, 200–480 px, resizable and collapsible | Workspace-specific browser, 32 px title bar, 26 px ordinary rows, 16 px indentation |
| Primary Work Area | Flexible central region | Workspace editor, contextual viewport navigation and overlays, work area maximization |
| Secondary Sidebar | 304 px default, 240–520 px, resizable and collapsible | Selection-driven Inspector and contextual tools, 32 px header |
| Bottom Panel | Below main work area, 180 px expanded by default, 120 px minimum, at most half the work area | Diagnostics, logs, charts and current test results, 30 px tab strip |
| Status Bar | Full width at bottom, 24 px high, 8 px horizontal padding | Application and validation state, display units and useful contextual settings |

The Project selector exposes project creation, opening, recent entries, saving, settings, revealing the folder and closing.
Display the Project name and make the full path available.
Undo and Redo apply to authored edits.
Use stable command placement and explain unavailable actions.
Use 8 px Command Bar padding, 12 px group spacing, 20 px toolbar icons and 12 px labels.
Overflow lower-priority groups before wrapping or horizontal scrolling.
An active tool displays its selected mode until the user exits or changes tools.

The Activity Bar uses 20 px icons and 12 px labels.
Clicking the selected workspace preserves its layout.
Keyboard focus is distinct from workspace selection.
Review conflicts before standardizing `Cmd/Ctrl + 1`, `2` and `3`.

Drag the Structure divider to resize the sidebar.
At narrow widths, the available range adapts to leave room for the work area and Inspector.
Collapse Structure from its title bar and reopen it from the Application Header.
Reopening restores the remembered width within the available space and brings the selected row into view.
The Inspector and Problems stay available while Structure is collapsed.
The Primary Sidebar may include a filter when its content benefits from filtering.
Relationship rows use subtitles to keep both endpoint names readable.
Disclosure controls expand or collapse a tree item independently of its selection.
Assembly drag operations require explicit authored semantics, particularly when physical attachment would change.

Use shared selection across the workspace editor, browser and Inspector.
Show context for empty selection, object properties for a single selection, mixed values for compatible selections, and only applicable information and actions for incompatible selections.
Display read-only properties and clear selection when its object is deleted.
**Maximize Work Area** temporarily hides the surrounding panels and restores their previous layout, including the Structure sidebar's open or collapsed state.
Global navigation and execution state stay visible.

The Bottom Panel starts collapsed when its content is optional.
Ordinary warnings and logs update a Status Bar indicator without resizing the editor.
Open output when the user explicitly requests a command whose output is part of the workflow.
Diagnostic entries should navigate to an actionable source where available.
The Status Bar uses text and indicators for persistent state and can link to the relevant tab or settings.
Use **Problems** for current authored source and model diagnostics, and **Logs** for retained application messages.

## Design workspace

Design owns geometry, mechanical composition, materials, mass and inertia, physical capability specifications, and built-in simulation parameters.
Develop owns application software and operating settings, and Test owns the environment and execution.
The active Design context determines the Command Bar, Browser, Inspector and editable geometry.

| Context | Browser | Authoring |
| --- | --- | --- |
| System Assembly | Component occurrences and their relationships | Insert, place and rigidly attach Components through their Mounts |
| Component Design | Owned Sketches, Solids, Joints, Mounts and capabilities of an integrated Component | Author parametric and imported geometry, internal mechanisms, and physical capabilities |
| Component Assembly | Constituent occurrences and relationships of a composite Component | Assemble Components and expose child Mounts |

The Design Command Bar identifies the active scope, definition and containing assembly in one row.
Opening a Component from an assembly enters its definition and shows the occurrence path in the navigation control.
Open that control and choose **Back to** the containing assembly to restore its view and selection.
The CAD Timeline shows local CAD Solid history in Component Design.

The Assembly Browser conveys containment and shows Mount connections as separate relationships.
The Components group appears first and Connections starts collapsed.
An integrated Component appears as an encapsulated unit in the assembly, and a composite can expand to show its constituent occurrences.
Use the shared 26 px tree rows and 16 px indentation.
Visibility and row actions preserve selection, and visibility affects only the engineering view.
The Component Browser groups owned entities and presents material and simulation settings as properties of those entities.

The same navigation control lists **Project definitions**, including the System and local Components that are absent from the current assembly.
A standalone Component remains fully editable in Design.
Selecting an occurrence exposes its placement and shared definition identity.
Duplicate creates another occurrence of the same definition, while Make Independent Copy gives the selected occurrence its own local definition.
Edit Definition enters the local definition within Design, and edits there affect all its occurrences.
Library definitions open read-only and can be copied into editable Project source.
In an open Project, choose **Create Editable Copy** on a Component from the installed Library.
Studio registers a new local definition, records its origin, and opens it in Design with the Project's existing edits intact.
A composite copy keeps each constituent linked to its exact Library definition and preserves its authored occurrence and placement.
Surrounding assembly geometry is available at reduced opacity as read-only modeling context, with a default of 20% in the approved design.
An editable integrated Component can temporarily display separately saved Components and Systems through **View → Load Temporary Reference**.
Each reference is confined to that design context and supplies numerical geometry without adding a Project dependency or occurrence.
**Done** exits the definition context, and **Save Project** persists the edits.

### Assembly workflows

The assembly Command Bar groups inserting, assembling, transforming, and inspecting Components.
The Component menu offers a Project Component, a Library Component, or a new Component.
**Design a Component** opens a draft in the assembly immediately with the next available name, such as **Component 1**.
**Finish Component** adds the definition and occurrence in one Undo step.
**Project Settings → Resources → Create Component** saves a standalone definition and opens it in Design without placing an occurrence.
The current Project keeps its startup entry and other working changes, and the Component is available for later placement.
An integrated bracket or plate can be entirely passive.

After choosing an existing Component, return to placement with a translucent preview, transform controls, precise position fields, and relevant compatible Mount markers.
Confirm the placement and any explicitly reviewed connection together, or cancel the pending operation.
Unattached placement is valid while authoring, and readiness validation determines whether the resulting assembly can run.
Replacement validates affected Mount connections and software contracts.

**Move**, **Rotate** and **Align** change placement.
For parts already positioned in a System or composite Component, use **Attach → Attach at current positions…**.
Choose a Solid in each occurrence, review the highlighted endpoints and the collision-shape overlap check, then choose **Apply attachment** to preserve both placements.
To inspect an existing Attachment, expand **Connections** in the Assembly Browser and select its row.
The anchored Inspector shows the parent and attached Solid, their offsets and the effect of an offset change.
It scrolls independently while keeping the Attachment actions visible.
In a System, **View → Attachment fit** measures the connected Solid pairs.
Choose **Inspect** beside a result to show that connection’s measurement in the viewport.
The summary still shows the fit status for the whole assembly.
Open the result in the viewport to see each pair, its contact, gap or interference, and whether the measurement used CAD surfaces or collision shapes.
Choose **Inspect** on a result that needs review to open the owning connection with both endpoint offsets.
The parent remains fixed when you edit the connection, and Studio previews the movement of the attached group before Apply.
The status bar counts attachments whose endpoint geometry still needs review.
Open the count, expand the entry in Console and choose **Review attachment…**.
**Apply** records the current geometry for those endpoints, and **Save** persists the review.
Creating or removing a persistent rigid connection is a separate authored operation, presented as **Attach** or **Detach** in the Chapter 07A direction.
The contextual task identifies the actual Mount endpoints and shows the effect before confirmation.
A Joint defines motion between Solids inside an integrated Component.

**Connect Mounts** uses a contextual Task Panel to pick two accessible Mounts on different Components and preview their rigid placement using the authored Mount frames.
The preview highlights the connected parts that will move and requires review before committing the attachment.
Respect existing attachment relationships during transforms and report conflicts before moving a part.
Visibility of a nested Mount is independent of its accessibility from the active assembly.
**Align** is a required positioning operation for multiple Solids or Component occurrences using selected geometric references.
The workflow should show the reference geometry and which elements will move before applying the placement.
**Connect Mounts** establishes a persistent attachment relationship.
The current alignment tools use placement origins or exact planar geometry.
In **Align to Plane**, hover over a flat face to see its exact boundary and the name of the fixed part before clicking.
After selecting the fixed face, hover over a selected moving part to see its eligible surface point.
The viewport marks rejected references before selection and keeps the fixed plane and picked points visible through Preview Alignment.
In Design, the **Mounts** section adds and edits Solid-local Mounts on Integrated Components and exposes direct child Mounts on Composites.
Select a Mount to show its frame in the viewport.
A Composite's exposure picker lists each direct child's accessible Mounts.
For an authored CAD Box, **Placement source → Linked CAD Box face** saves a signed side and a two-coordinate anchor, with a normal offset and a Solid-local rotation.
Apply checks the exact face, and the editor reports when a saved reference needs repair.

### Parametric CAD

For a saved Component in a closed Project, `phoxal-studio cad import` reviews a GLB mesh or a single STEP Solid before saving it.
Use `--up`, `--forward` and `--scale` when a GLB uses different source axes or units.
For a mesh that cannot supply derived mass, provide `--mass-kg`, `--inertia-kg-m2` and, when needed, `--center-m`.
Repeat the review command with `--accept` and its token to save the Solid and the asset bytes together.
Studio uses the core GLB material when an optional clearcoat is present.

In the Solid’s **Geometry** tab, choose **Export Solid…** to save applied geometry as STEP, STL or 3MF.
STEP uses the Solid’s own coordinates.
STL and 3MF use millimetres and place the part at the print origin.

Select a Solid and open **Appearance** to edit its surface color using a preset, an sRGB hex value, or exact channels.
For a Solid that references a GLB or STEP file directly, choose **Override color** to replace the imported RGB color while keeping its transparency.
Choose **Imported colors** to restore the file's appearance.
Review the change in the viewport, choose **Apply**, then **Save** the Component.
If **Color by Component** is active, use **Show Solid colors** to see the Solid's authored appearance.

Use **View → Section Analysis** in a Component or System to inspect the inside of the active design.
Choose an origin plane or **Pick Planar Face**, then drag the viewport handle or enter an exact **Offset**.
When the model lies entirely on one side of the origin plane, the section starts at the middle of its bounds along that axis.
Choose **Flip** to show the opposite side of the same plane.
The button stays selected while the flipped side is displayed, and the offset stays fixed.
Amber caps show closed cut contours, with holes left open.
Close the section to return to the full model and resume editing.
Section Analysis changes the rendered view.
Source, simulation and geometry exports retain the complete model.

Design must support native parametric modeling of routine robotics parts such as adapters, brackets, chassis parts and enclosures in integrated Component definitions.
The required 2D Sketch editor creates and edits dimension-driven geometry on principal planes, custom planes and planar faces.
Prioritize lines, rectangles, circles and arcs, construction geometry, snapping and basic geometric relationships, and multiple closed profiles.
Named parameters and unit-aware expressions drive dimensions so editing a value regenerates the dependent geometry.
Choose **Solid** or **Mechanics** beside the **Component Design** context.
The selected tab changes the tools at the upper edge of the viewport.
**Sketch Editing** opens in the orthographic viewport, with the Sketch name, **Cancel Sketch** and **Finish Sketch** above the drawing tools.
The Sketch toolbar uses 18 px outlined icons on 32 px controls, with tool names and instructions on hover or keyboard focus.
The Sketch Palette holds the plane, dimensions and profile selection.
When choosing **Planar face**, hover over a surface to check whether it can place the Sketch.
Studio outlines a usable flat face and marks an ineligible surface with an amber cue.
Once Sketch editing begins, nearby unlinked Solids appear as translucent references so the profile, grid and dimensions are easy to read.
Its status counts open paths and closed profiles separately, so a Sketch can show both.
Construction guides have their own status when they are the only geometry.
**Invalid Geometry** names the part of the draft that needs correction, and **Conflicting Constraints** explains which relationships prevent the draft from finishing.
A Component Sketch can hold closed profiles, open paths and construction geometry on one plane.
Draw rectangles, circles, and closed line and arc outlines in the viewport.
Drag polygon and contour vertices, arc through points, open-path points, and construction line endpoints directly in Select.
Select a straight contour segment and use **Constraints** to apply **Horizontal** or **Vertical**, or remove its axis constraint while preserving its current coordinates.
Choose **Coincident** to pick an open-path endpoint to move, then an endpoint to keep in place.
A shared endpoint becomes one authored vertex.
If the resulting contour is closed and valid, Studio creates a profile immediately.
A boundary drawn strictly inside a single unused profile becomes a cutout if it clears the existing cutouts.
If the outer region already drives a CAD feature or several profiles enclose the boundary, Studio keeps a separate profile.
Click inside the innermost region to select it in Sketch Editing or during Extrude and Revolve.
Use the profile picker when crossing or coincident regions share the same position.
Use **Use as Cutout** to move an unreferenced inner profile into an enclosing profile that can accept it.
Choose **Make Separate Profile** on a cutout to reuse that exact boundary as a standalone feature input.
Studio explains when either change affects a linked CAD feature and preserves the enclosing profile's reference.
Use the panel icons beside **Finish Sketch** to collapse the Component Browser and Sketch Palette independently for the current editing session.
**Sketch settings** exposes the plane and offset, and the selected contour keeps coordinates and segment tools in separate disclosures.
Dragging a literal coordinate moves its linked points together and updates related segments.
An expression keeps control of its coordinate, and a driven line endpoint follows its reference segment.
If the proposed move would invalidate the Sketch, Studio keeps the last valid geometry and explains what blocked the move.
Select a circular arc in a closed contour and choose **Dimension** to edit its radius while keeping both endpoints fixed.
The Sketch Palette reports the minimum radius for the selected endpoints and shows the value and expression for formula-driven contour coordinates.
Use the Palette's **Parameters** section to edit those expressions.

The Design viewport starts in **Select only**.
It also starts in **Shaded with Edges**, which draws visible boundaries of CAD Solids, STEP geometry and supported primitives over their shaded surfaces.
Choose **Shaded** under **View** to hide the usual object edges.
While **View** is open, right-drag to orbit, middle-drag to pan, and use the mouse wheel or pinch to zoom over the exposed viewport.
Display settings, guide toggles, camera projection and **Frame all** keep the menu open.
Scroll inside the menu in a short window to reach lower rows.
Click outside the menu, click **View** again, or press Escape to dismiss it.
When selected geometry has display edges, Studio highlights its visible boundaries and keeps its surface colors.
Geometry without display edges uses a surface highlight for selection.
Choose **Color by Component** to inspect assembly ownership with a temporary color for each occurrence.
The Assembly Browser uses matching icon colors, and repeated instances of the same Component can be distinguished.
Choose **Shaded with Edges** to return to the authored appearance.
Choose **Transform objects** to show the movement and rotation handles for a selected object.
The **Solid** toolbar groups creation, sweeps, finishing and repetition in one row.
**Solid** and **Mechanics** use the same 18 px outlined icons, button states and menu chevrons as Sketch Editing, with a 12 px caption under each icon.
At compact widths, **More tools** keeps Pattern and Mirror together, and widening the window restores their individual tiles.
Keep exact face and edge selection and multi-selection available to the relevant CAD tools.
Prioritize extrusions and cuts, revolutions, holes, Booleans, fillets and chamfers, mirrors and patterns, and preserve shell authoring for enclosures.
These operations open a Task Panel beside the viewport.
The operation and its target stay at the top, and **Cancel** and the current preview or confirmation action stay in the footer while the fields scroll.
Extrude follows the Sketch normal for positive depth.
Use **Flip direction** or enter a negative depth to extrude on the opposite side, for example to cut into a part from its upper face.
The normal **Save** and **Open Simulation** actions return after the task closes.
Sketch Editing keeps **Finish Sketch** above the viewport.

Select a CAD Solid and choose **Hole** to place a through or blind hole.
Hover over a visible flat base face to check its outline and eligibility.
Click it to place the center, then enter the diameter and, for a blind hole, the depth.
The viewport shows the center and diameter, and the coordinate fields let you refine the position in Solid-local units.
Expand **Choose Entry Side** to place the hole with coordinates when the face is out of view.
Use **Preview Hole** to inspect the exact cut, **Edit Hole** to revise it, or **Add Hole** to add it to the CAD Timeline.

Select an active hole or Boolean operation in the CAD Timeline, then choose **Pattern** or **Mirror** in the **Solid** toolbar.
For a linear pattern, set the total count including the original, the spacing, and the Solid-local direction.
Enable **Second direction** to make a grid from the same feature.
Choose two different Solid-local axes and set the signed spacing and count for each.
The two counts multiply to at most 64 total positions, including the original.
A circular pattern uses the same count with a rotation axis, center and sweep angle.
For a mirrored copy, select a Solid-local plane and enter its offset.
Build an exact preview to check the resulting Solid before adding the operation to the Timeline.
If the rebuild fails at a pattern position, Studio identifies the position and keeps the inputs available for correction.
For a grid, the diagnostic identifies the row along the second axis and the position along the first axis.

Select a CAD Solid and choose **Fillet** or **Chamfer** to enter **Select Edges**.
An eligible edge under the pointer is outlined in cyan before you click.
Click visible straight base edges to add them to the selection, and click a selected edge again to remove it.
Visible selected segments stay highlighted while you orbit, and **Select by Reference** exposes the local plane and position fields.
Enter a radius or distance, then use **Preview Fillet** or **Preview Chamfer** to rebuild the exact 3D candidate.
Use **Edit Edges** to return to the original geometry or **Cancel** to discard the preview.
Choose **Add Fillet** or **Add Chamfer** to write one operation to the CAD Timeline.

Select a CAD Solid and choose **Shell** on the **Solid** tab to make an enclosure.
Hover over a visible planar base face to check its outline and eligibility.
Click a visible planar base face to open that side, and click it again to remove it from the selection.
The viewport outlines each selected opening, and **Select by Side** offers the signed local sides as an alternative to picking in the viewport.
Enter a wall thickness or a named length parameter, then choose **Preview Shell** to inspect the exact cavity.
Use **Edit Openings** to revise the selection or **Cancel** to discard the preview.
Choose **Add Shell** to save one operation in the CAD Timeline.

The Solid owns its saved feature history, and several editable operations can produce one physical Solid.
Users can review feature inputs and previews, edit, suppress or remove operations, and Undo authored changes.
The **CAD Timeline** at the bottom of Design is available when the active Component contains CAD Solids and no modeling task is open.
Choose a Solid in the Timeline to browse its independent base and ordered operations.
Selecting a Joint or clearing the selection keeps the last viewed Solid's history visible.
When a new operation is appended to that history, the Timeline brings it into view and keeps earlier steps reachable by scrolling.
Each step opens **CAD Features** at the selected operation.
The history Inspector uses the same anchored panel as Solid properties.
Opening the panel or narrowing the window reframes the selected Solid if panels would cover it.
You can hide the Inspector and reopen it at any step from the Timeline.
Long history details scroll above the action row.
Dimension expression fields show the resolved length and explain the unit convention for bare numbers.
Enter an explicit unit such as `5 mm` or refer to a CAD parameter, then choose **Apply Dimensions**.
The clean inspector follows committed changes, including CLI applies and Undo or Redo, while keeping the selected operation open.
**Used by** and **Source feature** link the original operation and its mirrors or patterns.
Suppress the active copies before suppressing their source, and restore the source before restoring its copies.
Removing a source requires removing every copy, including suppressed copies.
Suppressed Timeline entries keep their names and use a pause icon.
For a sweep, the panel identifies the Sketch and the exact profile used by that operation.
For fillets and chamfers, the panel lists the base, the signed planes of each selected edge, and its local segment position when present.
For a Shell, it shows the base and the selected opening faces.
For an extrusion or revolution, **Edit Sketch** opens the linked Component Sketch and **Edit Sweep…** opens the operation parameters.
**Finish Sketch** rebuilds the affected Solid histories before applying a change to a shared Sketch.
After editing a Sketch that drives a Solid, Design restores the previous model view so the rebuilt part is visible again.
While a feature preview is being prepared, the viewport keeps the current geometry visible and the task reports the active step beside the dimensions and **Cancel**.
Rebuilds from a Sketch or CAD history edit report the current Solid when more than one history is affected.
Regeneration identifies missing or ambiguous geometry references for repair.
A failed history edit preserves the last valid Solid and keeps **Cancel** available beside **Apply Dimensions**.
When the worker identifies the failing feature, the Timeline marks that step and **Rebuild details** shows the worker's diagnostic.
Selecting the marked step opens its details while retaining the original dimension draft.
Mounts, Joints and capabilities remain mechanical or physical entities with their own authored references.

For complex or specialized Solid edits, use external CAD such as Fusion or FreeCAD.
Use **Import** and place a single closed STEP Solid to start an editable local CAD history.
After you choose a file, Studio names it and reports the current stage while it prepares the geometry.
Use **Cancel import** to return to Design before the placement preview appears.
Use **Place** to add the prepared Solid and its source file to the owning Component.
The CAD Timeline records that STEP as the base for native features.
When placing a Sketch on a planar face, Studio fits the available geometry and offers **Frame geometry** to refit after navigating.
A STEP model with several closed bodies is placed as one rigid Solid, so all supplier geometry stays together for placement and fit inspection.
You can add named Mounts to the imported Solid and use them when connecting it to other Components.
Studio preserves the original STEP inside the owning package in both cases.
Use **Replace geometry…** in Solid properties to review the local bounds before replacing an existing base.
Primitive Solids, precise STEP exchange and manufacturing export remain part of the workflow.

Qualify the native workflow through creating and revising a robot part, updating related geometry and preparing the result for use in its assembly and for export.
Qualify STEP import and native extension with a representative externally edited part.
The focused v1 constraint inventory, sketch editing controls, feature-history presentation, and later feature priorities remain open.
The approved architecture excludes a general constraint solver and cross-definition associative modeling from v1.
See the [CAD and mechanical foundation](IMPLEMENTATION.md#4-build-the-cad-and-mechanical-foundation) for the settled source and geometry scope.

### Current Design workflows

The Design activity opens the existing mechanical editors.
The Add menu can use a Project or Library Component, design a new Component in its assembly or choose an existing Component source.
Choose **Design a Component** to start working on the new draft.
Use **Rename Component** in the draft header to change its default name.
The assembly stays visible as read-only reference geometry while the new Component is editable.
**Cancel design** returns to the assembly immediately when the draft is empty.
Once you have made edits, choose **Discard design** to leave or **Keep editing** to stay.
Escape or closing the confirmation keeps the Component draft open.
**Finish Component** places the new occurrence and records the designed definition together in one Undo step.
Save the assembly to write the Component and its Project declaration.
Use the assembly's connection tools to attach the placed Component.
**Add → Use Component from Project…** searches the saved Project for local Component definitions and exact installed Component pins.
You can open the picker or start an attachment while inspecting a selected occurrence.
If you have changed its properties, apply or cancel those edits first.
**Choose Component File…** opens a Component file in the same placement review.
An external file remains a read-only linked definition with its recorded UID.
Choose a Component to preview its occurrence in the assembly and adjust its pose with the viewport transform tools or numeric fields.
The placement panel shows the source definition and the editable name of this occurrence.
Choose **Move** for the translation arrows and planes, or **Rotate** for the rotation rings.
The position and rotation fields remain available in either mode.
Switch on **Connect using Mounts** in the placement panel to choose an accessible fixed and moving Mount.
**Review Mount Alignment** frames the two Solids and shows how the Mounts meet before applying the placement.
**Place and attach** commits the placement and named rigid attachment as one Undo action.
**Place Component** commits the placement by itself, and **Cancel** discards the pending occurrence and attachment.
An occurrence's **Open Component** action navigates to its definition, and **Source → Make Unique…** reviews an independent copy.
The Inspector places these actions next to the occurrence name, above its source details and relationships.
Linked definitions show **Read-only** next to the Design mode tabs.
For an eligible Component directly in the Project System, **Source → Replace Component…** opens saved Project definitions and installed pins.
The review validates the replacement geometry and attachment endpoints while keeping the occurrence ID, pose and connections.
To install an editable copy of a pinned Library Component, choose that copy under **Replace Component…**.
Existing direct Solid connections can carry over when the copy retains their endpoints, geometry and poses.
Use named Mounts to replace a Component with a different design.
If a Behavior or Controller setting measures the Component, the review shows the resulting length in the Project display unit before you apply.
The replacement must still supply each referenced CAD parameter, primitive cylinder or pair of Solid origins.
For a wired integrated Component with supported built-in simulation providers and a separate virtual Host, the review also checks the candidate System's existing typed connections.
If a Rust input used by the review changes before **Apply**, Studio requires a fresh review.
**Apply** changes the selected occurrence's source in one Undo action.
**Connect surfaces…** offers the existing Joint or attachment workflow, with a separate alignment review when attaching parts.
In an editable System or Composite, **Connections → Add → Connect Mounts** chooses a fixed and a moving Mount from its direct Components.
**Review Mount Alignment** matches their authored frames and previews the moving connected group while the fixed Component stays in place.
Use **Flip facing direction** and the twist angle to change the orientation and review the overlap result before **Attach**.
The attachment keeps both Mount names and applies the placements and connection as one Undo action.
**View → Mount markers** shows the frames accessible from the active Design scope, including Mounts on back faces.
The overlay starts off, and placement and connection tasks show their relevant Mount markers automatically.
A Composite exposes its published child Mounts to the containing assembly.
**Transform → Align Origins** keeps one selected part fixed and aligns the other selected Solids or Component occurrences along X, Y, or Z with a signed offset.
It reviews connected parts that will move and applies the placement as one Undo action.
Select one part and Shift-click any additional parts to move, then choose **Align → Align to Plane**.
Pick the fixed planar face and one surface point on each moving part in any order.
Use **Frame all parts** during picking to fit the assembly while keeping the references.
The review keeps the fixed reference and face normal visible and shows each part's signed movement at the chosen offset.
**Apply Alignment** translates the moving groups along the face normal in one Undo step, preserving rotations and existing attachments.
Use **Attach** afterward to create a connection at the resulting placement.
Choose **Measure → Clearance** and click two distinct Solids to check their fit at the applied placement.
Clearance draws the two closest points and their distance, marks contact, or shows the overlap volume and its centre.
The measurement uses exact CAD or analytic primitives and works before or after creating an attachment.
**Frame all parts** keeps the current picks and **Reset** starts a new pair.
In an editable integrated Component, choose **Solid → Sketch** and click **XY**, **XZ** or **YZ** in the viewport or command row.
To draw on existing geometry, choose **Planar face** and click inside a flat face on a Solid or a visible modeling reference.
Studio verifies the face in the CAD worker and aligns the drawing view to it.
If the face cannot supply a plane, the picker stays open for another selection.
**Cancel** or Escape leaves the picker without adding a Sketch.
Opening a saved Sketch goes directly to its stored plane.
Use the drawing controls and Sketch Palette to define profiles, dimensions and internal cutouts.
After placing the first point, press Tab in the viewport or choose **Dimension** to open exact input beside the drawing point.
The fields stay in place while you type, even with the Sketch Palette hidden.
Use width and height for a rectangle, diameter for a circle, length and angle for a line, and the through and end coordinates for an arc.
Leave a field empty to take that value from the pointer.
For a rectangle, position the pointer on the side of the starting corner where the rectangle should extend.
The preview updates before placement.
Press Tab to reach the next field, then press Enter, use the placement button, or finish the gesture with a canvas click.
Press Escape to dismiss exact input and continue drawing the same step.
Draw a connected sequence with **Line** and **Arc**, then click its start marker to form a closed profile or choose **Finish Open Path** to keep it open.
In Select, **Display → Show Dimensions** controls whether dimensions remain visible when nothing is selected.
Continuous lines identify dimensions that drive a rectangle or circle.
Dashed lines identify measurements derived from the geometry.
Double-click an editable dimension in the viewport, enter a measurement and press Enter to apply it to the Sketch draft.
Hover a read-only measurement to see where to edit its source.
Press Escape to close the dimension editor with the previous measurement.
**Dimension** opens the editable annotation for the selected geometry even while annotations are hidden, or reveals the available geometry fields in the Sketch Palette.
Edit expression-driven coordinates and dimensions in the Sketch Palette.
Adjacent segments share one vertex, and other drawing tools can snap to saved path vertices.
In **Select**, click a point, line, arc, circle, or cutout boundary to select it in the viewport.
Click inside the material of a closed region to select the entire profile.
Click empty canvas or press Escape to clear a direct selection.
Cmd-click on macOS, Ctrl-click on other platforms, or Shift-click adds or removes points, curves and profiles from the selection.
The Sketch Palette shows properties for a single item and a count with **Remove Selection** for a group.
Select a curve and press Delete or Backspace to remove it.
To remove a whole profile, click inside it and press Delete or Backspace, or use **Remove Profile** in the Sketch Palette.
Deleting selected segments leaves the remaining pieces as open paths.
**Open at Selected Edge** removes the highlighted edge of an independent closed profile.
**Merge at Start** removes the selected contour junction and reconnects the closed outline.
Profiles with cutouts or constraints that open paths cannot preserve remain closed.
When a CAD feature uses a selected profile, the palette explains why removal is unavailable and the entire selection stays intact.
To remove a span bounded by intersections, choose **Trim**, hover over a curve to preview the red span, and click to remove it.
Other boundaries and construction lines separate the spans at their exact intersections.
The remaining pieces are editable open paths.
Profiles used by Solid features and profiles with cutouts or unsupported constraints can still guide Trim.
Press Escape to return to Select, then **Finish Sketch** to apply the draft as one Undo action.
Snap the last segment to the endpoints of an unbranched outline to create a closed profile automatically.
Studio selects the new profile and returns to Select.
A boundary drawn wholly inside an eligible exterior becomes a cutout, and the Sketch Palette reveals its dimensions.
To recover a profile from a specific set of paths, open **Path tools** and choose **Create Profile from Paths…** in the Sketch Palette.
Select the paths in the viewport or use their checkboxes in the palette.
Selected paths and their endpoints appear in blue while the outline is open.
When they form one closed outline without branches or crossings, Studio previews the closed profile in blue and enables **Create Profile**.
Choose **Create Profile** to replace the selected paths with the profile, then **Finish Sketch** to save it.
**Cancel** or Escape returns to Select with the paths intact.
**Add Cutout** selects the new cutout and scrolls its editable fields into view.
With **Select** active, drag the center of a circle or rectangle to move that boundary independently, including a cutout.
For polygon and contour cutouts, drag a vertex or an arc through point and inspect its coordinates in the Sketch Palette.
Coordinates that follow expressions stay fixed, and a move stops at the last valid position if a cutout would cross the surrounding profile or another cutout.
In **Sketch Editing**, choose **Construction** to start the Line tool and place a dashed reference between two endpoints.
Select the line to edit its endpoint coordinates in the Sketch Palette.
Its endpoints are available for snapping.
With an assembly or loaded reference visible, choose **Project Reference Line** in the Sketch Palette and pick two reference surface points.
Studio projects the exact hits into Sketch coordinates and stores a construction line whose endpoints can be edited directly.
The saved line keeps the captured coordinates when a reference moves or is removed.
Choose **Finish Sketch** to save the profiles, open paths and construction lines together.
**Extrude** and **Revolve** use the closed profiles.
Select the saved Sketch in **Structure → Sketches**, click inside a profile in the viewport, and choose **Extrude** or **Revolve** from the **Solid** command group.
You can also start the command first and click a compatible profile in the viewport.
Use **Frame Profiles** or press F to fit the choices, and use **Sketch profile** in the Task Panel to choose between overlapping profiles.
Choose **Operation** in the Task Panel, then set the sweep dimensions.
**New Solid** creates an independent body.
**Join**, **Cut** and **Intersect** apply the same profile to an existing **Target Solid** in the Component.
A selected eligible CAD Solid or the only eligible Solid is chosen automatically.
When several targets are available, choose the intended Solid before applying the feature.
The CAD worker builds the exact **3D Preview** for the current valid settings.
The first preview keeps the other local Solids in view.
Blue marks a New Solid, teal marks the added material in Join, and translucent orange marks the material removed by Cut or Intersect.
The Task Panel labels the material cue.
Choose **Frame Preview** or press F to fit it in the viewport.
Revolve shows the selected rotation axis in the viewport.
If the axis crosses the profile, the viewport shows it in red on a face-on view until you correct **Axis offset**.
Fillet and Chamfer keep the original affected edges highlighted against the rebuilt result.
If the worker reports an error, correct the settings or open **Details** for its diagnostic.
**Create Solid**, **Join**, **Cut** or **Intersect** becomes available when the matching preview is ready.
Applying the result selects its Solid and updates the CAD Timeline in one Undo action.
When editing an existing sweep, **Apply** keeps the original feature and Sketch link.
**Cancel** discards the preview and restores the opening camera.
The linked operation builds at the profile's authored position in the Component frame.
**Assembly references** toggles the installed parts while editing a Component in its assembly.
The 3D viewport shades these parts translucently, and Sketch Editing fades them further so the active lines and dimensions remain legible.
The toggle is available in both views and changes only reference visibility during Sketch Editing.
Sketch Editing fits the active profiles and paths in context and keeps longer construction guides available for panning and snapping.
The Component Browser and Sketch Palette sit inside the viewport and each can be hidden from the Sketch context row.
Press F to fit the Sketch between the visible panels.
When room for the Sketch is limited, Studio temporarily hides one panel.
Use the panel controls to choose which panel takes priority until space returns.
Use **Display** to show or hide dimensions, constraint symbols, closed-profile fill and the Sketch grid, or to turn geometry snapping on or off.
The viewport shows the active plane, the current grid spacing in Project units, and whether snapping is on.
Grid spacing adapts as you zoom, and the plane axes and origin remain visible with the grid hidden.
Drawing tools show the nearest sketch origin, endpoint or exact edge midpoint as a labelled marker before placement.
Use **View → Frame Assembly Reference** in Component Design to see the rest of the assembly.
**Create Sketch on Face** and **Create Sketch on Reference Face** record the numerical plane and position of a picked planar face in the Sketch.
A new Sketch and a later Solid operation are separate Undo actions.
See [geometry authoring and manufacturing export](ASSETS.md) for existing commands and supported shapes.

The Design Command Bar identifies the active mechanical scope and read-only status, and its breadcrumb shows the containing assembly and the Component definition.
An in-place Component draft uses a highlighted **Editing** header with its current name, the containing assembly, and actions to rename, finish, or cancel the design.
The Assembly and Component Browsers sit inside the Design viewport and scroll when their contents reach the available height.
The **Self-collision** control stays above the scrolling hierarchy and shows the current internal collision policy.
Selecting a Component occurrence, Solid, Joint or capability opens its Inspector on the right.
If the Inspector covers the inspected geometry when it opens or the layout changes, Studio moves that geometry into the clear viewport.
This keeps the current viewing angle and zooms out only when needed to fit the selection.
Pan, orbit and zoom remain available while the Inspector is open.
Use the panel controls to hide either panel independently.
Hiding the Inspector retains the selection and its current edits.
Press F to frame the selection between the visible panels, or Shift+F to frame the full model there.
On a narrow window, showing one panel can temporarily hide the other until both fit again.
The 3D viewport follows Studio's Light or Dark appearance.
The breadcrumb menu also opens the Project's declared System and local Components.
Switching targets retains the Project's authored drafts, Undo history, and any captured Run, and starts the selected definition at its own root.
Save and recovery cover edits made across the Project's visited targets.
An occurrence reached as a read-only link stays read-only even when the same definition can be edited independently through Project definitions.
Empty Browser groups start collapsed and retain their add controls.
In the Assembly Browser, an empty Components heading keeps its add control visible and becomes a disclosure when it has rows.
The first placement reveals its row automatically, including when a CLI edit places it in the open assembly.
In Component Design, the Solid tab starts with Sketches collapsed when the definition already contains Solids.
An empty Sketches or Solids heading keeps its add control available.
The first Solid from a live CLI edit appears in the Browser as soon as the batch applies.
The Mechanics tab starts with groups collapsed so the Joints and Mounts headings stay visible.
Each tab remembers its group disclosures while you work.
Search includes folded groups, and selecting a new object reveals its row.
A blank System or Component shows a small prompt directly on the viewport.
In a saved Project, **Add Existing Component…** offers the Project's declared Components, the Library, and a Component file.

## Scene Assembly

Open **Design** from Test, or choose **Edit in Design** to work on that specific Scene.
The **Scene Browser** lists the environment, participants and placement frames in the authored world.
Use **Add to Scene → Design a Component** to create a local Component in a saved Scene.
The surrounding participants appear as translucent modeling references while you edit the Component.
**Finish Component** adds it to the Scene in one Undo step.
Shift-click Component participants in the Scene Browser and choose **Create Assembly**.
Studio places one reusable local assembly in the Scene, keeps the selected parts at their existing poses, and opens it in Design.
The selected definitions keep their identities and source ownership.
If a selected Component is fixed, the assembly inherits that anchor.
Select at most one fixed participant, and resolve any Scenario overrides or connections that refer to the selected paths before grouping.
Choose **Attach → Attach at current positions…** to connect two specific bodies without moving them.
For a motor bench, attach the support to the housing and the wheel to the output shaft.
The assembly owns both connections.
Use **Open in Test** from the Scene or an opened participant definition to return to the same Scene capture.
Develop uses the Scene as a navigator to participant software.

## Execution in the shell

The Header identifies active execution with explicit Simulation or Hardware labels and relevant state.
Leaving Test pauses free simulation and retains its captured world and playback position.
Design displays the authored world while the capture stays available in Test.
Return to Test to resume the previous capture or choose **Restart with changes** when the authored setup has changed.
Play and Restart capture applied source from the current session, including unsaved edits.
Use **Save** separately when you want to write those changes to disk.
Use Play, Pause, Resume, Step, Reset and Stop to control free simulation.
When a run needs build files, the transport shows the download size before Play and the viewport reports progress after Play.
Select a captured occurrence to inspect it in Quick View beside Structure, or open **View run data** for detailed observations.
From Quick View or the **Signals** tab, choose **Open in Design** to open the selected occurrence’s authored definition.
Studio pauses a running simulation and returns to the same selection and capture through **Open in Test**.
If a captured occurrence has been removed or replaced in the authored setup, its shortcut is unavailable.
In the Test Run inspector, select an independent System to see its estimated draw for the last completed interval and energy consumed in the current Run generation.
Select the Battery to inspect its charge and storage telemetry where a modeled Battery is present.
The saved `run` report lists each modeled Battery once in `batteries`, with its stored energy, charge fraction, and latest load and charge interval.
In an open simulation, use `studio run observe --target subject/battery/cell` with the exact Battery occurrence address to read the same fields.
The remaining-time estimate uses smoothed net draw and is unavailable while charging or depleted.
Use **Grab** to apply bounded force to a captured Solid, including a spring-loaded plunger.
Grab keeps the model clear of Quick View, and **Select** restores the card for the selected occurrence.
Press a body to acquire its exact surface point, then drag to apply force.
A stationary hold leaves the simulation unchanged.
When paused, the drag is queued until Step or Resume.
Release lets go without changing the saved placement.
Scenarios can send typed Commands and observe State and Events through the captured System's Controller.
Hardware Test exposes the captured Controller's public Command inputs during a test supervised by Studio.

A physical target connected and disarmed permits ordinary navigation.
An armed or actuating target requires a confirmed safe stop and release of actuation authority before navigating away from Hardware Test.
An unknown hardware state remains visibly unresolved.
Distinguish a requested software stop, an acknowledgment and a confirmed safe state.
The independent physical emergency stop remains available at the hardware boundary.

## Project and Library

The Welcome screen replaces the engineering shell in a window without an open Project or standalone file.
**New Project** creates a folder and its startup definition.
**New Standalone…** opens a Component, Scene or Scenario draft that can be saved outside a Project.
**Open Project or File…** opens existing work directly.
**Find in Folder…** reviews Projects and standalone files under the selected folder and adds the checked results to Recents.
Each Project appears once in the results, including when its owned definitions are in subfolders.
Recents shows each item's name, folder, type and last opened date when available.
Opening a Project row loads its current startup definition.
Its contextual actions reveal the folder, organize tags, pin or unpin the Project, and remove it from Recents while preserving the Project files.
Robot, Component and Behavior templates seed the same Project format.
A Robot template starts with a System in Design, a Component template starts with a standalone Component in Design, and a Behavior template starts with a standalone Behavior in Develop.
The Welcome navigation is 224 px wide at desktop widths and wraps above the list in narrow windows.
Recent rows are 72 px high.
New Project uses a single approximately 560 px wide dialog with a template, name, location and inline validation.

Each Studio window owns one active Project, and its header shows the Project name.
The file workflow uses explicit Project Save, an unsaved indicator, and a Save, Discard or Cancel choice when closing dirty source.
Workspace changes preserve pending edits.
An external file change while a document is dirty requires explicit conflict handling that preserves both sets of work.
An incomplete engineering configuration can be saved while diagnostics explain why it cannot yet run.

The Library is one engineering browser shared between global browsing and contextual insertion.
It displays Components, Behaviors, Systems and Scenes with searchable technical metadata, versions and availability of hardware and simulation support.
Its layout uses a 184 px category sidebar, flexible results and a 320 px detail pane inside a preferred 1120 × 720 px modal.
The 860 × 520 px minimum is constrained by the window.
Compact result rows are 58 px high, the search field is 28 px high, and the footer is 48 px high.
Results and details scroll independently, and narrow layouts can present details as a dedicated view.
Mixed search results label the resource kind, and the details panel keeps exact IDs under Source identity.
The preview reports geometry loading and rendering within the thumbnail area, with the details and browsing controls available throughout.
Select another resource to replace a preview in progress.
From an open Project, choose **Add to Project** on an eligible entry from an installed Library release.
Studio saves a UID dependency alias in `project.xml` through the Project save journal.
The Project owns the release tag and commit, and the browser uses that snapshot to show each definition's published version.
An existing dependency reuses its alias, and the browser shows **Added to Project**.
**Create Project from System…** reviews a new editable Project from an installed System, including its owned files and pinned external definitions.
When the published Project declares Scenarios for that System, the same review includes their local Scenes and Rust programs.
Independent Library Scenes stay pinned to the exact snapshot.
The review shows the destination and exact Library snapshot before creating the new folder.
**Add to Project** imports eligible bundled Components and Behaviors as editable Project packages with a new UID and recorded source provenance.
Repeated import reuses the existing Project copy.
**Open Read-only** browses Library originals, and an imported entry offers **Open Project Copy**.
Contextual insertion filters the same browser to resources suitable for the destination and places occurrences independently of adding the dependency or Project copy.
In Design, **Use Component from Library…** offers **Add to Project** for a Component that the Project does not yet contain.
An installed release supplies an exact dependency, while the bundled Library supplies an editable Project copy.
The Library stays open so you can choose **Place Component** and review the occurrence in the viewport.
Canceling placement or undoing the occurrence preserves the Project copy or dependency for use from the Project picker.
In Develop, **Behavior → From Library…** attaches an installed Behavior through an exact Project pin or creates and attaches an editable copy of a bundled package.
Undo removes the Behavior occurrence and retains the Project resource.
The [native Project lifecycle review](DESIGN_REVIEW_EVIDENCE.md#project-lifecycle-from-welcome-to-release) covers Welcome, bundled Library search and read-only navigation.
Adding an external System establishes a reference for a Scene.
Choose **Add to Systems** in a stopped Scene to preview an existing System or Component alongside the other participants.
Use the viewport handles or exact position and rotation fields to adjust the preview.
With Ground enabled, the incoming occurrence starts on the ground and **Set on Ground** recalculates that height after a move or rotation.
Choose **Fixed to Environment** and review the anchor body when the occurrence should stay in place.
**Place System** or **Place Component** applies the name, pose and placement mode together as one undoable edit.
Project Settings contains General, Resources and Dependencies.
General saves the Project name and length display unit using **Save changes** in the footer.
Studio displays lengths in millimetres by default.
Choose metres, millimetres, or the Application default while leaving authored geometry in its original units.
Design fields keep a comparable display resolution when units change and omit trailing zeros.
Positions and rotations round to the displayed precision, and focusing an editable field reveals the full numeric value.
The resource and dependency views use the shared domain resolver.
The dialog inspects the saved manifest, its declared definitions, the pinned snapshot and its resolved Library dependencies.
For a Project that uses an installed Library snapshot, Dependencies can review a newer installed snapshot and show the current and replacement tag, commit and dependency versions.
Apply changes the saved Project pin after validating the source closure.
Retained Runs continue using their captured inputs.
When the exact snapshot is stored inside the Project for offline use, its pin stays fixed so the definitions and Rust dependencies continue to use the same Library sources.
General shows the application length display default alongside the saved Project metadata.
Resources can create and save the sole owned System in a Project that started with another definition.
Resources identifies the currently open definition and shows each saved resource's type, version and path.
Component creation opens a dedicated form with **Create and Open** and **Cancel** in the footer.
Opening a saved resource uses the ordinary source navigation and unsaved-change flow.
The System definition menu opens the Bill of Materials for the current authored design.
The view expands composite Components and shows integrated Component quantities and unambiguous modeled materials.
Options for purchasing and manufacturing appear when their Components declare procurement details.
**Create Scenario** from a saved Project System names the trial, places that System as its subject, and opens its world setup.
Creating a Scenario from a standalone saved System puts an owned copy in the new package and preserves the original source.
**Save as Scenario** in a simulation preview carries the selected placement into the new Scenario and keeps the copied environment separate.
The destination review identifies whether the Scenario uses the existing Project System or a new local copy.
In Scenario Setup, edit **System under test** to change the subject's initial placement.
Edit an independent participant's trial placement through its own Scenario override.
Use **Change Scene** in Structure to select a local Scene or choose a Library Scene.
The Library chooser shows the exact installed release before linking, and the linked Scene is read-only.
Save the Scenario to keep the environment link and the trial placements.
The reusable Scene keeps its own placements and can include an independent occurrence of the same System under a different ID.
The approved free simulation workflow has its own placement and interaction setup and can run without a Scenario.
Contextual Project resource selectors use the saved definition index and filter it to the active destination.
Design uses a declared Project Component to create an occurrence through the ordinary placement and attachment review.
Reusing that definition preserves its identity and gives each occurrence independent placement and applicable settings.
Keep application preferences in Application Settings, Host configuration in Develop, and simulation configuration in Test.
Dependency distribution and publishing details remain under refinement.

## Accepted Develop workspace

Develop composes and configures existing Rust contracts, and its source actions open the configured external editor.
The Composition Editor defaults to a typed connection graph and offers a searchable table for precise endpoint review.
Both views edit the same authoritative connections and use one selection-driven Inspector.
The Software Browser projects Composition, Controller, Behaviors and Drivers from the current System.
A Driver follows its Component occurrence, and its hardware and simulation implementations share one contract and one graph node.
The graph layout and grouping are presentation choices and leave the authored execution topology intact.
Choose **Software** or **Hardware** within Develop.
The Hardware Inspector shows the selected System Host's operating system, CPU architecture and platform.
Use **Open Host Component…** to review or edit the platform on the Computing capability that owns it.
Select **Jetson Linux** or **Raspberry Pi OS Trixie** to set the corresponding physical target.
Select **Simulation only** for a Computing capability with no physical target.
Studio derives the Rust target from the selected platform and shows it under **Build details**.
The System's resource assignments remain available under **System resources**.
Choose a Battery in the charging connection dialog and select **Apply connection** to assign it.
Use **Remove connection** to clear an existing assignment.
Use **Add cable** to connect two named Component interfaces, or **Edit** to reconnect or disconnect an existing cable.
The **Component interfaces** table shows the Component's name, authored interface identifier, connector type and connection status.
Choose **Connect…** on an available port to start a cable with the first endpoint selected.
Choose **Edit cable…** on a connected port to open its cable, or **Cables…** on a shared RS485 port to choose an existing cable or add another.
The endpoint pickers account for interface kind, USB role, occupied sockets and shared RS485 buses.
Each applied cable change has one Undo step.
**GPIO requirements** lists each scoped Driver requirement and its reachable authored Host interfaces.
After saving the System, use **Export GPIO requirements…** to write the JSON request used by the Development Host review.
**Check compilation** compiles the applied System's selected hardware software in the offline managed Linux builder for the authored Rust target.
The Inspector shows whether the local builder is ready and gives the download size before a first check.
Studio prepares the builder during the check and reports transfer progress beside **Cancel check**.
The result distinguishes an application constructor check from a package and connection check and gives the reason for the narrower scope.
The result shows **Outdated** when captured inputs change and reports separately when compilation passes without verifiable input freshness.
**Cancel check** waits for the compiler worker to finish canceling before allowing a new check.
Open **Check details** for the build environment, exact logical Host and Rust target, declared Linux runtime packages and any freshness diagnostics.
Checking requires no physical machine and grants no resource authority.
Switching between the views preserves the Software selection and the Graph or Table view.
Interaction with the actual machine belongs to **Test → Hardware**.

In a System, open **Develop** to see the software graph.
The Development Browser lists each installed Driver and Behavior occurrence.
Drivers with the same label show their full occurrence paths in the browser so that two copies of a composite can be told apart.
Select a Component in Design and open Develop to inspect its Driver.
In **Driver configuration**, choose **Check now** to check saved code in the managed build environment and open **Check summary**.
If the environment needs setup, **Set up and check** prepares it before compilation and shows the current step.
Automatic checks watch saved changes once the environment is ready.
Use **Compiler output** for detailed diagnostics.
For a composite with several Drivers, choose the constituent by its occurrence path.
Returning through Design preserves that choice and any unapplied edits in the Design occurrence editor.
Select a node or an authored connection to inspect it, or use **Table** to find a route by endpoint or payload.
Selecting a route emphasizes its line, endpoint nodes and port names, and softens unrelated lines.
Selecting a node emphasizes all routes attached to it.
Forward routes use a direct curve when it clears other nodes, and return routes pass around the node layout.
Arrowheads follow the direction of software connections.
Dashed lines identify Controller public mappings.
When the Inspector narrows the graph, the selected connection keeps both endpoint nodes in view.
The graph keeps focused port names visible at smaller zoom levels than regular port names when space permits.
The connection Table and Inspector show Driver and Behavior names alongside port names.
The endpoint pickers show Driver occurrence names.
Hover to see the stable address used in the System source.
Select a Behavior to inspect its operating settings and open its Rust package in the configured editor.
**Implementation** identifies the Rust package's origin and provides **Open Code…** where the source is available to edit.
**Operating settings** belong to the System.
**Driver settings** identify the active defaults or System overrides for the selected occurrence.
Open **Review settings…** to read the Driver's settings contract and apply overrides to that occurrence.
Expand **Ports** to inspect the port declarations, and **System validation** to inspect the last System result while keeping the selected Behavior or Driver.
Geometry-linked settings show the resolved value and the Solid names used to compute it.
Choose **Reveal in Design** to frame the referenced Solids and **Back to setting** to return to the same Behavior or Controller.
While editing, choose **Pick in Design** beside the Solid field, then click an eligible Solid in the viewport.
Studio returns the chosen Solid to the draft for review before Apply.
For an origin distance, choose either endpoint independently.
For a CAD parameter, choose the parameter after picking its Solid.
Use **Cancel pick** or Escape to return to the draft with its original selection.
Apply valid changes and use **Save** in Develop to write the applied source.
**Validate** reads public Rust contracts and checks the System's wiring.
Studio compiles Rust contracts in the offline managed Linux builder and shows the current stage beside **Cancel validation**.
On first use, Studio can prepare the build environment before checking the wiring.
Canceling keeps the previous validation result.
After validation, expand a payload in the Inspector to see its declared fields, types and units.
The Table and graph tooltips show payload type names, and a selected public mapping exposes its target's payload in the Inspector.
Square, round and diamond markers identify Command, State and Event ports when the contract is available.
Drag an output to an input to review the exact pair in the Inspector.
Use **Find Compatible Inputs** to check candidate inputs for the selected output.
On first use, the Inspector shows the build environment download size before starting a connection check.
Start the check from the Inspector to show download progress, and use **Cancel check** or **Cancel review** to stop while keeping the draft.
Choose **Connect** when both endpoints use the same Rust payload and protocol.
For independently authored payloads, choose **Review Selected Input** to compare the compiler-reported Rust types, their package versions and the shared wire schema.
Inspect each endpoint's source and confirm that its meaning, units, reference frame and valid values agree before choosing **Confirm and Connect**.
Incompatible wire schemas require a transformation in a Behavior.
Save the System to retain the connection and its confirmation.
After a wiring-only edit, **Wiring changed** marks the whole-System validation as out of date.
The graph keeps the checked port declarations available so you can draw the next cable and check that pair.
If the Rust inputs change, select the connection and use **Review Confirmation** to renew the evidence for the same connection.
The table shows the same route and supports editing, removal and Undo.
The Graph draws a dashed Public mapping from a declarative Controller port to its existing endpoint.
Select the line or an Inspector row to highlight that mapping and see its full target path.
The connection Table lists the authored internal routes.
Use **Graph filters** to find nodes, isolate a node and its neighbors, filter by category or show connected ports.
Framing, zoom and filtering change only the view.
The default graph frame fits the available space when the window or Inspector changes size.
When a qualified name would clip in a compact node, the graph uses its final segment if that name is unique within the node.
Hover over the port for its full address.
Manual zoom and pan preserve your view, and **Frame all** restores automatic framing.
**Behavior** opens the Project chooser, Library or package creation task.
**Build** opens the target selection and build actions.
Library Systems show **Read-only** in the Develop command bar on both pages.
Use **Software** to inspect nodes and routes in Graph or Table, and **Hardware** to inspect the authored Host, cables and interfaces.
Open a Project copy to edit a Library System.

## Accepted build, release and Hardware Test direction

The Status Bar shows **Current** or **Outdated** for the selected execution target using artifact status supplied by the build subsystem.
In Develop, the selected Simulation target has a **Not built** status before the first attempt.
Select the indicator to open that target's **Build Output**.
Show managed environment download, preparation and compilation as progress during the existing Develop workflow.
Keep detailed diagnostics in Build Output and manage toolchains, VMs and generated Cargo projects internally.
Build, Play and Test prepare a fresh environment when the existing managed files fail verification.
Studio keeps the earlier files in app state after publishing the verified replacement.

**Create Release…** belongs in the Project menu.
The action opens a modal for naming the release, selecting existing immutable artifacts, reviewing available qualification evidence and choosing a ZIP destination.
Studio reports the source review, artifact checks, archive writing and final verification in that dialog.
The release name and selected artifacts remain visible during export, with **Cancel export** available until the result appears.
Hardware development can use the current target artifact before a named release exists.

### Current Simulation build workflows

In Develop, open **Build** and choose **Build Simulation** to compile a standalone application at a 2 ms step from the applied System edits and resolved dependencies.
The selected System Host determines the managed simulation profile.
A virtual Host uses the **Managed Linux** target with the Virtual Linux ARM64 profile.
A supported Jetson Orin target uses **Jetson Orin**, and the exact Pi target uses **Raspberry Pi 2B**.
The Jetson profile uses Ubuntu 24.04 ARM64 on an Apple silicon Mac, and the Pi profile uses the managed ARM32 cross-builder and runtime.
Choose **Prepare and Build** when the required managed environment is absent.
Studio identifies the download and shows preparation and compilation progress inline with **Cancel Build**.
With the environment installed, **Build Simulation** compiles independently of Run.
Start the build from the Develop **Build** menu or from **Build Output**.
The **Build** menu lists the two available targets and marks the selected one.
The status bar names the target and current stage while the job runs.
Open **Build Output** from that status for the detailed step and the cancellation action.
Closing the window or switching workspaces keeps the build running.
Choose **Cancel Build** to stop the attempt, then **Retry Build** to start again after cleanup completes.
Build Output shows a successful application's Host, execution backend, Rust target, step and size.
An authored or Rust input change marks the retained application **Outdated**.
Rust input capture includes declared library and build-script files outside package directories and inherited Cargo workspace manifests.
A failed attempt shows **Build failed** and any actionable compiler diagnostics.
For an editable authored package identified by the compiler, **Open Code…** opens that package through the configured editor workflow.
Build Output makes this the primary recovery action and keeps **Retry Build** available beside it.
Build Output keeps a **Previous successful build** section and shows whether that artifact is **Current** or **Outdated**.
The authored Host determines the simulation target.
Build Output retains the last successful artifact for each target.

Run and Scenario freshness indicators describe their own captured inputs.
Test's Build Output shows source, application, geometry and initialization progress from free Simulation preparation.
It retains compiler diagnostics on failure and summarizes captured Host applications after success.
Scene recovery displays the failing authored package and prioritizes **Open Code…** when that source is editable.
If a restart fails while the previous Run is paused, Build Output confirms that its simulation time and observations are preserved.
Play and authored Scenario tests use managed Linux.
The Scenario's Rust program uses its own virtual ARM64 environment for both Background and Viewport execution.
A Pi System uses the ARM32 runtime for its subject application.
When an environment is missing, Studio lists the required setup and resumes the requested action after successful preparation.
If the configured runtime is present but its managed builder is missing, **Build unavailable** opens the reason next to the playback controls.
The managed run stops at preparation and does not invoke workstation Cargo in this state.
The [managed Raspberry Pi 2B build, Run, and Scenario workflows](#current-cli-workflows) are also available through the CLI.
Use **Test → Hardware** to build and test the saved System on an enrolled Development Host.

### Current Create Release workflow

Save the Project, finish any open edits, and use **Build Simulation** in Develop for each standalone target to include.
To include qualification evidence, run an explicit Scenario for the Project's declared System and keep its passing result available in the current session.
To include the exact Development Host build, use **Build Candidate** in **Test → Hardware**.
Run the staged candidate and wait for the Host to confirm resource release.
Studio retains the report for the matching candidate in the current Project session.
Choose **Create Release…** from the Project menu, enter the release name, select the existing artifacts to include, and choose **Save Release…** to write a new ZIP.
Studio checks saved source and existing captures before enabling export.
The dialog identifies captures that need to be rebuilt or rerun and shows the Rust target for the available standalone Builds.
For a hardware candidate it shows the compatible board, Linux architecture, logical Host and availability of a hardware test report.
After saving on macOS, **Reveal in Finder** selects the ZIP.
The same Project action is available while viewing captured Scenario results for a saved Project.
The Scenario choice shows its name, execution mode, and passing case count.
It packages the exact tested subject application and links its qualification report, native Scenario executable and Scenario program lockfile to that artifact.
Each standalone Build remains an independent choice.
Use a destination outside the Project's authored Rust packages.
The ZIP includes the saved Project's supported definitions, such as declared Scenes, Scenarios, Components and Behaviors, together with local model assets and the authored Cargo closure for both Driver modes.
It also carries the pinned Library definitions, their dependencies and model assets, and the license and notice files discovered alongside those sources.
`release.json` identifies the exact Library tag and commit.
Extract the ZIP and open the `project_manifest` path recorded in `release.json`.
To check the extracted files first, run `phoxal-studio release verify extracted/release.json`.
For a Project without sibling source folders this is `project/project.xml`.
Bundled linked Projects and standalone definitions keep their authored relative layout, so they resolve after extraction without retargeting the Scene or System.
Studio displays the main Project path after saving when the archive has a nested layout.
Included Library sources resolve with an empty Library cache.
It also includes the exact captured application and Cargo lockfile for each selected target, with file sizes and SHA-256 checksums in `release.json`.
Creating the ZIP uses existing captures and leaves the live Project source unchanged.
A release requires the compiler dependencies reported by Cargo to match the captured build inputs.
When Studio supplies the SDK for a versioned dependency, the ZIP preserves its source and companion macros separately from authored packages.
The release manifest identifies the SDK version and included location.
Opening the extracted Project makes Studio use that SDK for its versioned dependencies.
If the saved Scenario inputs change, run it again before packaging qualification evidence.
The CLI also creates releases from sealed Build and Scenario artifact directories.
Use `build --physical --release-ready` and then `release create --hardware <directory>` to include a sealed Raspberry Pi 2B or Jetson Orin Nano candidate.
The ZIP preserves its executable, Cargo lockfile, hardware manifest and source seal as one candidate directory.
The manifest carries the candidate ID, declared target and runtime resource requirements.
After a CLI hardware test, use `phoxal-studio host hardware report <test-id> <host-ip:port> --enrollment <private-workstation-state>`.
Save its successful JSON output as `hardware-test.json` in the matching sealed candidate directory before creating the release.
Create Release checks the report's candidate ID against the exact hardware manifest, executable and lockfile.
The ZIP records the run ID, Host environment, authorization, stop outcome, execution counts and checksums of the binding files used for preparation.
Host-local resource bindings and workstation credentials stay outside the archive.
An emulated test remains explicitly marked as emulated.
For a linked Project or standalone package with redistribution restrictions, clear its checkbox under **Sources to include**.
The ZIP records the named source, restore directory, exact paths, sizes and SHA-256 checksums in `release.json` while omitting its files.
Artifacts using that source become unavailable in the release dialog.
Restore the recorded files to their listed paths before opening the extracted Project for offline use.

## Accepted Test workspace

**Simulation** and **Hardware** are destinations inside Test.
Opening Hardware shows the selected physical Host, its connection and authorization, runtime requirements, resource bindings, Driver checks and actual execution status.
Readiness comes from `phoxal-host` and the execution subsystem.
Physical preparation, activation, observation and stop each use their own explicit controls and feedback.
Connection, artifact transfer, application startup and actuation authorization remain separate states even when Studio guides the engineer through them together.
Step, Reset and Fast are simulation operations.
Hardware remains a development test of the current System, with verification and measured qualification evidence shown separately.

Choose **Open Simulation** in Design to open a temporary setup of the current Component or System on **Default ground**.
Add a Component to an empty System and connect any loose parts before opening its simulation.
The preview opens in Test with **Play**, **Return to source** and **Save as Scenario** visible.
Returning to source retains the preview so you can resume it from Design.
For a headless preview, run `phoxal-studio run component.xml --steps 40` or `phoxal-studio run system.xml --steps 40`.
The JSON result identifies the saved source and the default ground under `preview`.
Each Solid in `bodies` reports the number of touching contact pairs and the number of predictive contact pairs at the last simulated step.
The CLI discards the temporary Scene when it exits.
From a System, open **Test → Simulation** and choose **Default ground**, a Project Scene, a saved Scene file or a Library Scene.
**Set up simulation** opens an editable temporary arrangement of that environment and places the current System in it.
The current design stays visible when its geometry is already prepared, including while additional Scene assets load.
Studio frames the temporary Scene when its geometry is ready.
Use **Position System** to enable viewport handles or edit the initial pose in Structure.
Use **Add participant** to place a Library or external System or Component with its own runtime occurrence.
The source Scene and the linked definitions remain separate from the setup's placement edits.
Scene Structure and the Environment Inspector open over the viewport and scroll within their own bounds.
Collapse either panel independently, or bring a temporarily hidden panel forward from the header or viewport toolbar when space is limited.
Framing fits the model in the clear area between visible panels.
If opening Environment or Run data would cover a previously framed Scene, Studio adjusts the view to keep it clear.
Choose **Play** to run the setup.
On first use, Play and Scenario tests automatically prepare the environments required by the authored Hosts.
The startup view shows download progress, preserves the visible scene and offers **Cancel preparation**.
When Free Play is preparing in the background, the application header shows its status.
During viewport Scenario preparation, the header identifies the authored Scene and System under test while the startup view shows progress.
The read-only capture label appears after Studio takes the snapshot for the run.
The Simulation viewport names selected and hovered occurrences by default.
Choose **View → Show All Names** to label visible participants without changing their placement or playback.
During playback, open **Robot → Frame Robot** to fit the selected System, or the primary System when no other System is selected.
Use **Follow Robot** to track that same occurrence while you orbit, pan or zoom.
You can inspect other Scene objects while still following the robot.
Choose **Following → Stop following** to keep the current view, or **View → Frame all** to return to the whole Scene.
Use **Save as Scenario** to keep the setup for repeatable testing, or **Close setup** to return to the Scene chooser.
Open an existing automated test from **Saved Scenarios**.
A Scenario owns the subject placement and its experiment, and can run interactively or as an automated test with a termination condition and typed assertions.
If the test's Cargo manifest is unavailable, the runner shows its path and offers **Configure test…**.
The configuration dialog identifies the saved test in its header and keeps the manifest and logical deadline together above the actions.
Restore the manifest or choose a valid one before starting the test.
The CLI checks the same saved manifest before preparing the build environment.
Unplanned manual intervention invalidates an automated result.
The Test context identifies the Scenario, whether its capture is current, and where to inspect the captured source and timing.
The application header names the Project or standalone work.
The Test context names the Scenario, the linked Scene and the System under test.
When the same name is already visible in the header, Test shows the role on its own.
The Project test target menu marks the open target **Current** and includes the filenames of Scenes that share a name.
Use **Setup needed** to inspect a sampling or delivery timing problem and open the affected capability in Design.
Review the suggested value in the capability Inspector, then choose **Apply** to update the Component or **Cancel** to keep its original value.
The Design toolbar shows **Draft edits** while the Inspector has unapplied changes.
The application header shows **Unsaved changes** after an edit updates the source in memory and before you save it to disk.
Use the Design breadcrumb to return to the Scene after reviewing the capability.
For a completed capture with applied unsaved source, **Save and run updated test** saves the Project before running with the captured seed selection.
An unresolved file conflict or recovery prompt keeps the old capture and prevents the replacement from starting.
For an outdated capture whose inputs are already saved, **Run updated test** uses those inputs and the captured seed selection.
Opening a visual capture leaves the robot unselected.
Choose a Component or Solid in Structure or the viewport to inspect its captured state.
The captured Structure lists an assembly's Components before its collapsed **Connections** row.
Expand **Connections** to inspect attachments, or select an attachment from **View → Joint markers** to reveal it under its owning occurrence.
Captured Structure and Quick View stay in the viewport, with **Run data** beside it and **Charts**, **Logs** and **Problems** below.
Captured Scenario Structure identifies the System **Under test** by its occurrence label or the System's authored name.
Click empty space to clear the selection.
Use **View → Collision shapes** to inspect the physics representation.
The orientation indicator stays visible when other guides are hidden.

A passing test leaves its outcome and check count in a compact strip beneath the viewport.
A failure opens the results drawer on an affected case and shows its failed checks first.
Choose **Inspect** under a failed check to locate its referenced Solid in the matching capture.
When the matching viewport capture is unavailable, expand **Recorded observation** to see a linked Solid's measurement from the check's boundary, if one was recorded.
The exported report preserves the order in which the Scenario recorded them.
When a case has captured Driver messages, **Checks** and **Driver logs** sit side by side in **Test results**.
**Driver logs** shows the newest retained messages first with their simulated time, severity and occurrence.
Filter by occurrence, message or severity, and choose **Open Driver in Develop** to inspect the authored Driver for that exact occurrence.
Switch back to **Test** to resume the same case, filter and camera.
Captured messages remain available when the current source no longer has a matching Driver.
Expand the strip to see assertion measurements, inspect setup warnings or open the case information to check its execution backend.
The expanded panel uses more height in a tall window and leaves more space for the viewport in a compact window.
Drag the drawer divider to resize it, or maximize the report and restore its previous height.
**Test results**, **Charts**, **Logs** and **Problems** use one bottom panel.
Test setup warnings belong to the captured results.
Click a Status Bar source or model problem count to open **Problems**, or choose **Console** to open **Logs**.
The selected object's Inspector stays available beside the viewport while any of those views is open.
Collapsing Results expands the viewport and preserves the camera and the selected object.

Play, Pause, Step and Stop are immediately below the viewport, above the diagnostics panel.
The elapsed clock and the measured **Actual speed** sit beside the controls.
**Realtime** and **Fast** set the requested pacing.
While playback is paused, the clock retains its value and the speed readout is blank.
Fast and headless execution preserve simulation semantics, sensor sampling and application cadence independently of rendering.
Use **Run options → Reset capture** to return to time zero with the captured inputs.
**Run options** also opens recorded data or starts again from current source.
An authored change during a Run shows **Setup changed** alongside **Restart with changes**.
A paused Run restarts at time zero and stays paused.

The capability Inspector distinguishes physical interaction, public Controller commands and direct device testing under explicit test authority.
Transient controls release on loss of focus, device or authority.
RGB and depth viewers display delivered frames with resolution, sample time and validity.
Choose **Expand frame** in the sensor Inspector to open a separate window for the selected camera.
**Fit** displays the whole image, and **1:1 pixels** displays one sensor pixel per display pixel with scrolling where needed.
Live, paused and recorded frames identify their source timing explicitly.
A completed capture reports whether the frame was fresh when captured.
The depth legend shows the captured clipping range and identifies black pixels as no return.
Live plots use bounded samples with source, time, units and availability, and preserve the distinction between modeled values and physical measurements.

In the selected object's **Signals** view, open **Add to Plot…** above its readouts.
**Captured observations** lists the scalar series recorded for that object, using the units of the capture.
Choose an observation to pin one plot in **Charts**.
Each card shows its value, sample time or availability, and the exact source occurrence marked **Simulated**.
Choose **Fit values** to scale numeric chart axes to usable samples in the visible time window.
Pins stay in Charts as you inspect other objects.
Use the remove icon on a chart card to remove its pin.
When the last pin is removed, Charts returns to the selected object's signals.
Free Simulation and Scenario captures keep separate sets of pins.
**Reset capture** keeps the pins for the same Run and starts a new sample history.
An unrelated new Run starts with its own pins, and pins are kept only in the current Studio session.

Shared selection should let a developer follow a failing Driver back to Develop or an attachment diagnostic back to Design.
These are acceptance requirements for the workspace.
## Accepted shared interaction patterns

Simple property edits commit inline.
Multi-step operations use a contextual task that keeps the required viewport or graph interactive and commits one reviewed transaction.
Independent operations use one ordinary modal at a time, with native file pickers returning to the invoking task.
The [design system](DESIGN_SYSTEM.md) specifies editing, menus and feedback.

Undo and Redo apply to authored transactions across the Project, including a grouped CLI commit through an active Studio session.
An Undo action leaves the current workspace in place and can offer a way to reveal the affected object.
View settings, simulation time, physical commands, builds and edits in an external Rust editor have separate lifecycles.
Essential actions remain discoverable outside context menus.
Deletion identifies affected references and confirms consequential changes under the domain's removal rules.

Preserve incomplete, serializable engineering drafts when opening, editing, saving and reopening a Project.
Distinguish document integrity, engineering completeness and target-specific readiness.
Validate reports unresolved references for later repair, while Build and Run enforce the inputs required by the selected operation.

Use stable definition, occurrence and endpoint identities for selection, breadcrumbs and navigation across Design, Develop and Test.
Provide contextual routes from a Component to its Driver, from a design-linked setting to its geometry, and from a fault to the responsible authored definition or Rust source.
Preserve the previous working context and leave execution under its existing controls.
Open **Search Project** and **Find Action** from the Application Header menu.
Use `Cmd/Ctrl + P` for **Search Project** and `Cmd/Ctrl + Shift + P` for **Find Action**.
Search Project matches names and paths in the current Project and opens the selected authored entity in its owning workspace and editing context.
Find Action searches a separate catalog of commands and uses the same availability, validation and authority checks as the normal controls.
Use Up and Down to move through the results, Return to select and Escape to close.
Keyboard shortcuts respect text editing, active tools and runtime input focus, and global shortcuts cannot start or arm physical hardware.
Published shortcut bindings require platform and conflict review.

The CLI uses the same authoritative editing session as Studio.
A dry run or failed grouped change leaves the source and Undo history intact.
A successful live transaction updates the relevant views while preserving unrelated drafts, and external changes leave active execution under its existing authority.
Explain current validation problems in context and link them to the appropriate field, feature, authored connection or external editor where available.
Click a source, model or attachment count in the Status Bar to open **Problems** in the current workspace.
The same list appears in the Test bottom panel and the docked or detached Console.
Each row shows its severity and subsystem, and available targets include the authored occurrence or source location.
Use **Review attachment…** to open that occurrence in Design and review its endpoint geometry before applying.
Source diagnostics open the affected authored object when available, or its owning definition when an invalid object cannot be displayed.
**Logs** retains the diagnostic messages as session history.
Clearing Logs leaves current Problems visible until their owners report them resolved.
Keep ordinary navigation responsive during long tasks and cancel the underlying operation at its actual transaction boundary.

In Design's System Assembly context, derive the bill of materials from the physical assembly and its eligible nested Components.
Use available procurement metadata to distinguish purchased and manufactured parts.
Create Release selects exact captured artifacts independently of Hardware Test and shows their compatibility and available test evidence.
Open Code uses the external editor preference, prompts on first use when unconfigured, and offers a custom command fallback.

## Accepted simulation fidelity design

Design edits a capability's physical specifications, limits and built-in simulation parameters in its contextual editor.
Develop owns the optional custom simulation Driver and shared application operating settings.
**Component Drivers** in a System's Develop workspace lists each installed Driver by occurrence path.
**Settings…** reads the selected Driver's portable Rust contract and edits only that occurrence's override.
For a hardware-only Driver, choose a physical target in Develop → Hardware before opening **Settings…**.
Studio reads the hardware Provider’s typed fields, units, defaults and ranges from a compiler artifact for that target.
You can edit these settings before connecting a Development Host.
When the required tools are missing, **Prepare Build Tools** shows the first-time download size and starts preparation.
The Component definition supplies shared defaults.
For a Behavior or executable Controller, **Operating settings** accepts a manual value or an explicit design-linked length.
The editor shows the selected source and its effective value at the initial placement.
Manual values remain available for calibration.
The binding workflow supports creating, inspecting, revealing its geometric source, editing, repairing and converting the value to manual configuration.
The resolved value stays read-only while the binding is active.
Use built-in model controls in the ordinary workflow and disclose custom implementation where needed.
Test owns simulation environment settings, live interaction, contextual telemetry and sensor viewers.
Battery owns charge telemetry, and System totals can lead back to the contributing capabilities.
Camera inspection presents the image sampled by the capability with its timing and validity alongside engineering views of the simulated world.
Labels and context distinguish configured values, modeled estimates, physical measurements and unavailable data.
An unavailable reading stays distinct from a recorded zero.
Library details describe the available provider and the scope of qualification.
The Vacuum editor groups authored cup geometry and simulation parameters, and Test identifies the simulated grip and last recorded interval separately from captured settings.
The RGB and depth inspectors label simulated frames and report resolution and timing only when a sampled frame is available.
Detailed capability labels and Inspector layout remain under refinement.

## Accepted CLI workflow

The CLI is the v1 integration surface for humans, external agents and CI, and ships in the Studio executable.
Use hierarchical generated help to discover domain operations and structured inputs.
Commands target an explicit or locally resolved Project and use its open Studio session when available.
Live edits join Studio's Undo history, and saved-source edits use the exclusive Project transaction.
Provide atomic grouped edits and dry-run validation.
Use bounded headless jobs for automated simulation and Scenarios.
Hardware actuation uses Studio's explicit authorization.
The [implementation plan](IMPLEMENTATION.md#6-establish-the-cli-foundation) records the approved engineering scope and remaining work.

## Current CLI workflows

Run `phoxal-studio project create --name "Bench rig" --destination bench-rig` to save a blank Project and its System in a new directory.
Run `phoxal-studio component create --project bench-rig --name "Motor bracket"` to add an owned Component to a closed Project.
The result gives the declared relative definition path, UID and revision for `project apply`.
Use `--folder` to choose its folder beneath `components/`.
Use `phoxal-studio project pin <UID> --tag <tag> --commit <full-commit>` in a closed Project to add a definition from an installed Library snapshot.
The command returns the alias for `attach_behavior` or `place_library_component` and reuses the alias when the same definition is already pinned.
Use `phoxal-studio behavior settings describe <behavior.xml>` to read declared field names, types, units, defaults and required values from the managed Rust builder.
The path comes from `library inspect` for a reusable definition or from `behavior settings inspect` for an attached occurrence.

The following operations are existing entry points for engineering with external harnesses.
Use `phoxal-studio --help` and the command's own help to discover supported options.

## Inspect a saved Project

Run `phoxal-studio project inspect` from the Project directory or one of its subdirectories to read its saved definition index and exact Library pins as JSON.
Use `phoxal-studio component list` to get the Project's declared Component definitions, including their paths, UIDs, versions and provenance.
Use `phoxal-studio component copy --library-alias <alias>` in a closed Project to create an editable copy of a pinned Library Component.
The copy has a fresh UID, records its upstream UID and version, and keeps any Composite members linked to the exact snapshot.
Use the returned definition path to edit or deliberately place the copy.
Use `phoxal-studio system inspect` while assembling a saved System.
It lists Component occurrences, Solid and Mount endpoints, initial System poses, Host choices and assembly diagnostics even when parts are disconnected.
Copy the reported `endpoint` strings into `attach_rigid_at_current_pose` and use the reported document revision in the grouped edit.
Use `phoxal-studio system validate` to validate the owned System and its source closure and return a JSON summary without building or running it.
Both commands report the System's `self_collision` policy.
Use `{"op":"set_self_collision","policy":"off"}` in a revision-checked System or Component batch to suppress ordinary collisions between its own bodies while preserving designated contact pairs.
Use `"policy":"authored"` to apply the usual Joint, attachment and explicit contact rules.
To compare solver settings, get the revision with `phoxal-studio studio inspect --project path/to/world.scene.xml`.
Target the same Scene with `studio edit` and include `{"op":"set_scene_physics","solver":"high","step_ns":2000000}` in the edit batch.
Use `"solver":"standard"` for the standard solver.
The edit preserves the Scene's gravity, ground, seed and lighting.
Use `move_scene_occurrence` on a Scene with a local occurrence ID, an absolute position in metres and a unit XYZW quaternion.
Moving a fixed occurrence preserves the selected anchor body and its local anchor pose.
The validation report includes `requires_host` and `host`.
When a Host is selected, `host` gives its qualified `component` occurrence and `computing` capability ID.
Use `phoxal-studio system bom` to report installed Component quantities, occurrence paths, procurement and modeled materials as JSON.
Use `phoxal-studio system bom --format csv > bom.csv` to produce the equivalent parts table.
The manufacturing material is an authored fabrication choice, while modeled materials describe the simulation.
A System that needs a Host can validate as an authored draft with `requires_host: true` and `host: null`.
Each command also accepts a Project directory or `project.xml` as a positional argument.

## Inspect an open Studio session

Use `phoxal-studio studio list` on macOS to list the saved roots currently open in Studio.
Run `phoxal-studio studio inspect` from inside the Project, or pass its directory or root XML with `--project`.
If more than one window owns that root, choose its ID from `studio list` and pass `--session`.
The output includes the open root's document revision, unsaved-change status, and Run status.
Inspection uses the live Studio session when open and the saved document when Studio is closed.

Use `phoxal-studio viewport capture --output current.png` to save the rendered model viewport from an open Studio session.
Select the session with the current directory, `--project`, or `--session`.
The PNG includes the current camera, selection, and visible viewport overlays.
The command returns the session, root revision, and pixel dimensions as JSON.
Choose a new filename for each capture.

Use `phoxal-studio viewport capture --view isometric --target rover/left-wheel --isolate --output wheel.png` to render an independent model view.
Add `--overlay attachment-fit` to measure and label gaps and interference in an applied System.
With a target, the overlay checks attachments that touch the target, including when isolation hides a mating Solid.
The JSON reply counts checked pairs, gaps, interference, and unavailable measurements.
Choose isometric or one of six axis views to frame the displayed model.
Pass an exact slash-separated Solid or occurrence address to frame its geometry, and add `--isolate` to render just that geometry.
A target with no explicit view uses the isometric camera.
The independent PNG contains 1280 × 960 pixels of model geometry and reports its view, target, and isolation in the JSON response.
For a Scene or Scenario with ground enabled, the independent view includes the presentation ground and contact shadows.
Isolation excludes the ground and shows only the targeted model.
The open viewport keeps its camera, selection, and overlays.

Use `phoxal-studio viewport render system.xml --view isometric --overlay attachment-fit --output fit.png` to render saved source without opening Studio.
The command accepts a Component, System, Scene, Scenario, or Project and uses the Project's default entry.
It loads saved geometry and lighting, uses the same camera, target, and isolation options, and reports the saved root revision.
An offscreen graphics adapter is required.

Use `phoxal-studio viewport render system.xml --view top --section xy --section-offset-mm 14 --output section.png` to render a section through a saved Component or System.
Choose `xy`, `xz`, or `yz` in the root coordinate frame.
The offset accepts signed millimetres along positive Z, Y, or X respectively.
Omit it to use the same starting cut as Studio.
To start from an exact planar face, use `--section-face motor/front --section-origin 0.011 0 0.05 --section-direction 0 0 -1` in place of `--section`.
Use the Solid's occurrence path and a ray in Solid-local coordinates, with the origin in metres.
The face starts at zero offset, and a negative offset moves into an outward-facing surface.
The JSON report includes the picked point and face normal in the root frame under `section.plane.root_plane`.
Add `--section-flip` to keep the opposite side of the same plane.
The render uses the Design section contours and amber caps, and the JSON report records the plane, offset, side and source revision.
Independent section renders frame the remaining geometry, including when a Solid or occurrence is selected as the target.

Use `phoxal-studio studio edit --if-revision <revision> --input edits.json` to apply a typed batch to the selected root.
Get the revision from `studio inspect` and use the same checkout or session ID for the edit.
List supported operations and field names with `studio edit --help`.
Use `phoxal-studio project edit-schema` to get the JSON Schema generated from the accepted batch types.
Use `phoxal-studio project apply --if-revision <revision> --input edits.json` to target the Project's declared System.
Use `--definition` to select a different owned definition path and get its token with `studio inspect --project <definition>`.
If Studio owns the Project, open the selected definition as the Project's current root before applying its batch.
Add `--dry-run` to either command to validate the complete batch before applying it.
The report keeps the current document revision and returns the candidate revision under `preview`.
The preview leaves source and Undo history unchanged.
In Studio, all operations share one Undo action and Save writes the updated XML.
With Studio closed, the command persists the batch through the package save transaction.
Studio and saved CLI mutations use the same write lock on the canonical Project or standalone package directory.
The lock also protects saved Scenario creation, Library updates, geometry replacement, and explicit recovery.
A stale revision, changed disk file, invalid operation, or pending recovery rejects the batch.

For a grouped batch, get each token with `phoxal-studio project revisions --definition system.xml --definition path/to/component.xml`.
Use `project edit-schema --grouped` for the input shape and supply a `documents` array with `definition`, `if_revision`, and `edits` for each target.
Run `project apply --input edits.json --dry-run` to review all candidate revisions together.
Apply the same input to commit the complete group through one Studio Undo action or one saved Project journal.
Grouped edits can target declared definitions while Studio shows another definition in the same Project.
Each group accepts up to 128 edits across up to 32 owned definitions.
Use a JSON input file of up to 1 MiB, including formatting.
The parsed batch can contain up to 256 KiB when serialized without indentation, in both saved and live Studio edits.

Use `set_solid_appearance` to give a local Solid the same appearance available in Studio's **Appearance** tab.
`cad inspect --solid <address>` returns its `appearance` record, which can be passed back to the edit.
Each edit takes the owning Component's local Solid ID.
Choose `surface_color` for a primitive or authored CAD Solid and `imported_color_override` for a directly linked GLB or STEP Solid.
Use `imported_colors` to restore the file's appearance.
Channels are normalized sRGB values from 0 to 1, and the imported RGB override retains the file's opacity.

```json
{"op":"set_solid_appearance","id":"cap","appearance":{"kind":"surface_color","rgba_srgb":[0.92,0.70,0.03,1.0]}}
```

In a grouped edit, use `set_physical_material` to define a named physical material and `set_solid_physics` to set local Solid mass properties or select a material.
Supply one or both fields to `set_solid_physics`.
The material values are local to the definition, and `{"kind":"default"}` restores the generic material.
Manual inertia has units of kg·m² about the Solid-local center of mass, in order xx, yy, zz, xy, xz, yz.
Writing explicit mass values confirms their review against the current document revision.
Use `{"kind":"calculated"}` to return to geometry-derived mass when the shape and collision policy support it.
The grouped preview validates the calculated result before publishing the candidate.
`cad inspect --solid <address>` reports the authored mass mode, material assignment and manual-review status under `physics`.

```json
[
  {"op":"set_physical_material","id":"steel","name":"Steel","density_kg_m3":7800,"friction":0.3,"restitution":0.1},
  {"op":"set_solid_physics","id":"shaft","material":{"kind":"local","id":"steel"},"mass":{"kind":"manual","mass_kg":0.002,"center_m":[0,0,0],"inertia_kg_m2":[4.9e-7,4.9e-7,1.3e-9,0,0,0]}}
]
```

To save applied edits in an open Project, review `save.definitions` and get `save.save_revision` from `project revisions` or a successful live grouped `project apply`.
Run `phoxal-studio project save --project <project> --if-revision <save_revision>` to write exactly that set through Studio's save journal.
The reply lists the saved definition paths and returns the next save token.
An empty set saves no files, and a stale token, unresolved editor draft, or unavailable Studio owner rejects the save.
Grouped edits applied with Studio closed already persist through the Project journal.

Use `attach_behavior` with a stable occurrence ID and a `source` of kind `local` with a declared `definition` path, or kind `library` with an existing `alias` from the exact installed snapshot.
Use `connect_ports` with a connection ID, an output path in `from`, and an input path in `to`, such as `motion.left.velocity` and `left.motor.velocity`.
Use `export_controller_port` with a public `port` name and its `target`, such as `drive` and `motion.drive`.
This adds a public entry to an export-only Controller and preserves its other exports.
An executable Controller declares its public ports in Rust.
Use `phoxal-studio check system.xml` to check the Rust ports and settings against the resolved contracts.
Use `phoxal-studio check component.xml` to check a Component's simulation bindings and `phoxal-studio check driver/Cargo.toml --driver-mode simulation` to check the selected Driver workspace package in the managed builder.
Run `phoxal-studio system ports <project>` to list the saved System's Rust ports as JSON.
Use `controller_ports` for the public addresses available to a Scenario, prefixing each path with its System occurrence ID.
The port report includes the serialized payload shape and, for declared Rust payloads, the type path, Cargo package and version.
An available `payload_rust.local_manifest` identifies the resolved Cargo manifest.
For a Library package, [declare the official Library Git dependency](SOURCE_AND_BINDINGS.md) so Studio resolves the exact Project pin during builds and release creation.
For a Project-owned package, use a relative Cargo path to the directory containing its manifest.
These commands prepare the managed builder on first use and send preparation progress to standard error.
Driver workspace checks default to `aarch64-unknown-linux-gnu` and accept `--target armv7-unknown-linux-gnueabihf`, which prepares the Raspberry Pi builder.
Run `phoxal-studio build system.xml --output build-output` to compile a saved System and write its simulation application, `Cargo.lock`, and `build.json` to a new directory.
Pass the Project directory to build its declared System.
Put output within a Rust package under `target/` so it stays outside the captured Cargo inputs.
Build, Run and Test print the active phase to standard error before working on the saved source.
First-use downloads show the transferred and total size, and a quiet phase reports its elapsed time every few seconds.
Standard output keeps the command result, so redirecting it to a file preserves the result while progress stays visible in the terminal.
The System's assigned Host determines the managed target.
Virtual Linux, Jetson Orin and Raspberry Pi share one managed Linux builder on Apple silicon.
Studio prepares the Raspberry Pi cross-tools and sysroot when a Pi build first needs them.
Declare tools run by `build.rs`, such as `gperf`, in the compiling package's `[package.metadata.phoxal.requirements.apt]` table as `builder = ["gperf"]`.
Studio automatically places requirements of build dependencies and procedural macros in the builder as well.
The Pi profile provisions those requirements as ARM64 packages and uses the pinned Raspberry Pi OS sysroot for ARM32 linking and simulation.
On Raspberry Pi, declare target libraries as `build` or `runtime` requirements in the Rust package that uses them.
The managed builder includes `pkg-config`.
Rust build scripts using the `pkg-config` crate find Raspberry Pi headers and libraries in the selected sysroot.
The `cc` crate uses the same sysroot for ARM32 C compilation, and native ARM64 build dependencies use the Ubuntu build tools.
Keep shared requirements in the main APT table and declare environment-specific versions in `apt.target.<environment>`.
The supported keys are `ubuntu-24-04` for the managed virtual environment, `jetson-linux` and `raspbian-trixie`.

```toml
[package.metadata.phoxal.requirements.apt]
builder = ["gperf"]
build = ["libusb-1.0-0-dev"]
runtime = ["libusb-1.0-0"]

[package.metadata.phoxal.requirements.apt.target.raspbian-trixie]
build = ["libusb-1.0-0-dev=2:1.0.28-1"]
```

In this example, the Raspberry Pi build uses the pinned version and an ARM64 Scenario runner resolves the shared libusb requirement in Ubuntu.
An environment table can add `build` and `runtime` selectors or add an exact version to a shared unpinned selector.
Two different exact versions for the same package in one environment fail with the Cargo manifest path.
Studio selects Ubuntu requirements for Cargo build dependencies and procedural macros that run on the managed builder.
The physical candidate records only shared and selected target runtime requirements.
Studio uses the pinned Raspberry Pi OS sysroot when it already satisfies the declarations.
For additional packages, Studio resolves them from Raspberry Pi OS's signed package indexes and installs them into a derived sysroot.
Compilation and emulated simulation mount the selected sysroot read-only.
A saved Project retains exact Raspberry Pi package versions and archive hashes in `dependency-locks/raspbian/` when you clear the build cache.
A package that cannot be resolved alongside the pinned Raspberry Pi OS packages appears in Build Output before compilation.
Use `--step-ns` to match the intended Scene's logical step, with a default of 2 ms.
Virtual Linux and Jetson Orin simulation builds finish after compilation and metadata admission.
The receipt identifies the captured System, Host, target, file sizes, and checksums.
Studio keeps each Project's effective Cargo locks under `dependency-locks/<definition UID>/<graph>/<Rust target>/Cargo.lock`.
Simulation, Scenario execution, Hardware Check and Hardware Build each use their own graph.
The first resolution writes the lock, and later runs seed Cargo from that file before consulting the build cache.
Clear Cache removes generated wrappers and compiled files while retaining the Project's dependency selections.
Cache sizes show allocated disk space, including for sparse managed Linux images.
For a Raspberry Pi 2B cross-build on Apple silicon, select a System Host that declares `linux`, `armv7`, `raspbian-trixie`, and `armv7-unknown-linux-gnueabihf`.
Run `phoxal-studio build system.xml --output build-output` and check `build.json` for the Rust target and `compile_only: true`.
This build provides an ARM hard-float application and matching Cargo lockfile for inspection.
Run `phoxal-studio run scene.xml --steps 20` for the Scene or `phoxal-studio test scenario.xml --seed 7 --report result.json` for a Scenario with a Pi System subject.
Run and Test also prepare the ARM32 runtime, which preserves the System's Host control and camera streams.

To save a headless camera sample, run `phoxal-studio run scene.xml --steps 17 --camera bench/camera/depth --camera-output depth.png`.
Use an exact camera address from the run's `perception` report and a new filename in an existing folder.
The command exports the fresh sample from the final observation and reports the file path, intrinsics, validity, and logical sample and delivery times under `camera_capture`.
It uses the same 8-bit RGB and raw 16-bit millimeter depth formats as live Studio capture.
If the run has no fresh sample at its last step, check the address, camera power, and sampling period and rerun with enough steps.
General cross-build APT support and hardware qualification remain open.
Use `phoxal-studio system inspect` to list the saved System's `host_candidates`.
Use `phoxal-studio system interfaces` to discover physical interface paths, occupied cables and available endpoints in the saved System.
The Develop Hardware cable table shows the Component name above each exact endpoint path.
Pass the returned paths as `from` and `to` in a grouped `set_cable` edit with a stable cable `id`.
Reuse the ID to reconnect the cable or pass it to `remove_cable` to disconnect.
Use `set_system_host` with the selected `component` path and `computing` ID in a grouped edit.
The selection identifies the System's logical Host for preparation and Build.
Use `phoxal-studio project create-scenario --name "Travel check" --with-test` to save a Scenario, a local Scene, and an attached Rust starter together.
The response gives the starter source, manifest, and authoring guide paths.
The starter reports **Unfinished** until you replace that result with assertions.
Use `set_scenario_program` on a declared Scenario with a program `id`, an existing Scenario-relative Cargo `manifest`, and a logical `timeout_ns`.
Use `connect_scenario_port` with a connection `id`, its `scenario_port`, and the public `controller` address such as `subject.drive`.
Choose `direction` `command` for a call to the Controller or `observe` for a reading from it.
Use `set_scenario_scene` with the `alias` of a pinned Library Scene to select the Scenario's environment.
The selected Scene must resolve with the authored subject and Scenario settings.
Use `phoxal-studio check <scenario.xml>` to verify its Rust program and `phoxal-studio test <scenario.xml> --seed 7 --report result.json` to run it.
For exact tested artifacts, run `phoxal-studio test scenario.xml --seed 7,11 --report result.json --artifacts tested-output` with one explicit Scenario and a new artifact directory.
Use separate report and artifact destinations outside tracked source.
The Scenario needs a declared System subject with an executable Host.
Every selected case must pass before the CLI publishes artifacts from the captured test.
A failed test still writes the ordinary report.
The directory contains the exact tested Host application, its generated `Cargo.lock`, the native `scenario` executable, the Scenario program's `scenario.Cargo.lock`, a byte-identical `report.json`, and `test-artifact.json`.
The receipt identifies the subject System and Scenario UIDs and source revisions, Host, execution backend, build profile where applicable, Rust target, and logical step.
It records SHA-256 checksums and byte counts for the application, both lockfiles, the Scenario program, and the report.
The export uses the already executed capture without rebuilding it.
Use the report as evidence for the executable whose checksum it records.

To create a named ZIP with a standalone Build and passing Scenario evidence, run these commands from the saved Project directory.

```sh
phoxal-studio build . --release-ready --output built
phoxal-studio test scenario.xml --report result.json --artifacts tested --release-ready
phoxal-studio release create . --name Prototype --build built --tested tested --output release.zip
```

`--release-ready` seals the captured Build or passing result against the complete saved source inventory, including linked sources.
Use `--build` for sealed standalone Builds and `--tested` for sealed passing Scenario artifacts, either separately or together.
Repeat `--tested` with different artifact directories to record several passing Scenario runs, including runs on the same simulation target.
Repeat `--build` for distinct standalone execution targets of the same Project.
Standalone sealing supports managed Linux targets and preserves the Pi Build's `compile_only: true` receipt field in the release manifest.
Raspberry Pi simulation artifacts and hardware candidates carry their captured native package selection into the extracted Project.
If a rebuild needs these packages, Studio retrieves the exact versions from the signed Raspberry Pi OS repositories and checks their archive hashes.
Rebuilding on a workstation without the packages in its cache requires access to those archives.
Use a new ZIP destination.
Release creation checks the saved source and the supplied artifact checksums, then packages the exact existing applications and qualification evidence without compiling or running them.
An identical copy of the saved Project can be packaged at another path.
Use `phoxal-studio release sources .` to list the archive-relative directories of linked Projects and standalone packages.
Pass `--reference-only project/marker` to `release create` to omit the files for that source.
Repeat the option to omit multiple directories.
Release creation rejects a selected artifact that uses an omitted source.
Extract the ZIP and restore any reference-only files to their recorded paths.
Run `phoxal-studio release verify extracted/release.json` to check the file sizes and SHA-256 checksums in the release manifest.
This covers the bundled Project and dependencies, applications, Rust and Raspberry Pi package lockfiles, test evidence, and restored source files.
The verification checks executable permissions for simulation applications and test programs and reports the first missing or changed file.

Use `phoxal-studio behavior settings inspect --occurrence motion` to read one Behavior's authored operating settings in the Project's System.
The JSON includes the current System revision, literal settings, stored design references, and either their effective length in metres or an explanation when a measurement is unavailable.
Use `set_behavior_setting` for a literal and `bind_behavior_setting` to record a CAD parameter, cylinder radius, Solid origin distance, or collision cylinder center distance.
For imported wheels, `cad inspect system.xml --solid left_drive/wheel` lists each authored collision cylinder under `solid.collision_cylinders` with its exact name, radius, and Solid-local Z interval in metres.
For a tread radius, select its name as `region` in a `cylinder_radius` binding.
For track width, use `cylinder_center_distance` with both Solid endpoints and the exact names of their tread regions.
Studio resolves the distance between the midpoints of those cylinders at the initial assembly placement.
In Develop, the equivalent value sources are **Cylinder region radius** and **Cylinder center distance**.
These operations can share one `project apply` batch and its dry-run validation.
**Validate** validates the settings against the Rust contract.

Use `phoxal-studio cad inspect system.xml --solid drive/adapter` to read a Solid's authored geometry and CAD history.
The report identifies both the selected root and the owning definition, with their separate revision tokens.
CAD results include named parameter expressions and evaluated metres, sketch references, the base, and ordered features with their suppression state.
Inspection uses applied drafts when Studio owns the Project, including when a different owned definition is open.

Run `phoxal-studio cad measure system.xml --input rays.json` to measure the distance between two Solid surface hits in metres.
Supply `from` and `to` rays with a `solid` address, an `origin_m` in Solid-local metres, and a Solid-local `direction`.
Optional `range_m` defaults to 10 m for each ray.
The report includes both hit points in the Solid and root frames and their captured source revisions.
The command measures exact CAD and STEP surfaces and analytic primitives.
When Studio owns the Project, measurement uses a snapshot of applied edits and runs in the background without changing the active view.
To measure against geometry from a separate saved Component or System, add `from_reference` or `to_reference` at the top level of the request.
Specify its `source` relative to the input file, plus the reference root's `position_m` and unit `rotation_xyzw` in the active definition's frame.
The ray's `solid` address and coordinates stay local to the selected Solid.
The reference witness reports the saved root revision and placement alongside its owner revision and surface points.
The measurement does not add a dependency or change either source.

Run `phoxal-studio cad plane <component.xml> --input face.json` to capture an exact flat face in the Component's local frame.
Supply a `face` ray with the same Solid-local coordinates as `cad measure`.
For a separate saved Component or System, add `reference` with `source`, `position_m` and `rotation_xyzw` using the same placement convention as the distance query.
Copy the returned `plane` directly into `upsert_cad_sketch` and use `root.document_revision` to review the resulting grouped edit.
The Sketch plane starts at the hit point and its positive Z follows the outward face normal.
The reference remains a read-only input to the query, so the resulting Sketch stores only the numeric plane.

Run `phoxal-studio cad clearance system.xml --between chassis/deck bracket-left/plate` to check two distinct Solids at their applied placements.
Use Solid IDs in a directly edited Component and full occurrence paths in an assembly.
The report includes the root and owning revisions and a `status` of `separated`, `contact`, or `interference`.
Separated Solids report the minimum distance and witnesses in root-frame metres.
Contact includes the closest witnesses within 1 µm, and interference reports common volume above 0.001 mm³ and its centre in the root frame.
The query uses the exact closed geometry of CAD, STEP and analytic primitives.
Display meshes cannot provide an exact clearance result.
An open Project supplies its applied source draft, and the query leaves that draft and the saved files as they were.

Use `set_cad_parameter` to define or update a named length expression, and `add_cad_hole` to append a through or blind hole on a signed local face.
Both operations use an exact Solid address within the owning definition and are available in `project edit-schema --grouped`.
An operation can use a named parameter set by an earlier edit in the same document batch.
Preview and apply rebuild the final shape through the exact CAD worker before accepting the complete group.
An invalid shape rejects the whole group without publishing any of its document changes.
In an open Project, the rebuild runs in the background and a successful group is one Undo action.

Use `add_cad_repetition` to append a linear pattern, circular pattern, or mirror to the CAD Solid using an earlier active hole or Boolean operation as `source`.
Add `"second":{"axis":"y","count":6,"spacing":"row_pitch"}` to a linear pattern's placement to make a grid.
The optional direction uses a different axis, accepts a signed length or expression, and multiplies the first count by the second.
The maximum is 64 total positions including the original.
Choose a new Solid-local `feature` ID and pass the placement in `placement`.
The count includes the original feature.
For circular patterns, `center_m` defaults to the Solid origin, and `sweep_deg` accepts a signed nonzero angle up to 360 degrees in either direction.
For mirrors, `offset` is an optional signed length expression along the plane normal and defaults to zero.
Operations can reference features created earlier in the same document batch and can use previously defined CAD parameters.
For example, the following three operations can be included in `edits` with the owning definition and its revision.

```json
[
  {"op":"add_cad_repetition","solid":"deck","feature":"mount_row","source":"mount","placement":{"kind":"linear_pattern","axis":"x","count":4,"spacing":"pitch"}},
  {"op":"add_cad_repetition","solid":"deck","feature":"mount_other_side","source":"mount","placement":{"kind":"mirror","plane":"xz","offset":"0 mm"}},
  {"op":"add_cad_repetition","solid":"deck","feature":"pilot_ring","source":"pilot","placement":{"kind":"circular_pattern","axis":"z","count":2,"center_m":[0,0,0],"sweep_deg":-180}}
]
```

Check the whole group with `project apply --dry-run` before applying it.
If an exact rebuild fails at a copied position, the diagnostic names the repetition and position, with the original counted as position 1.
`cad inspect` returns the reference feature and placement, including the authored expression and resolved metres for spacing and offset.

Run `cad pick` with `--kind base-edge` to obtain the retained straight edge and its exact endpoints from a saved CAD Solid.
Pass the returned `hit.reference` objects as `edges` in `add_cad_edge_treatment`.
Use `treatment` with `kind: fillet` and `radius`, or `kind: chamfer` and `distance`.
The dimensions accept length expressions.
An edge reference contains two signed local `planes` and can use `at_m` to distinguish a surviving segment on the remaining axis.
Run `cad pick` with `--kind base-face` to get a surviving planar side for `add_cad_shell`.
Pass the signed sides as `openings` and a length expression as `thickness`.
Both edits take the picked `base`, a local `solid` ID and a new `feature` ID.
Use the pick's `owner_revision` as the owning definition's `if_revision` in a grouped edit.
These picks support saved CAD boxes, sketch sweeps and package-owned STEP bases.
An unresolved ray returns a null hit.
`cad inspect` returns the base reference and the `finish` details, including selected edges or openings and the authored expression and resolved metres for each finishing dimension.

Use `set_component_cad_parameter` and `upsert_cad_sketch` to save a dimensioned Sketch in an integrated Component before creating a Solid.
Give each closed profile its own local ID and use the same IDs when editing the Sketch so dependent Solid operations continue to resolve their references.
Sketches accept principal and custom Component-local planes, rectangle and circle dimensions, polygons, line-and-arc contours, cutouts, construction lines and open paths.
Do not omit a profile used by an existing feature.
When updating an existing Sketch, omit `construction_lines` or `open_paths` to retain that geometry, or send an empty array to clear it.
`equal_diameters` lists pairs of circular boundaries with matching literal diameters or the same length expression.
Each boundary has a `profile` ID and an optional one-based `cutout` position.
Omit `equal_diameters` to keep existing pairs when their named circles and indexed cutouts still identify the same boundaries.
After replacing or reordering a referenced cutout, supply the pairs with the intended indices or an empty array to clear them.
`line_constraints` lists directed relationships with a `kind` of `parallel`, `perpendicular` or `equal`.
Each entry includes a `reference` and a `driven` segment, each identified by an `owner` ID and one-based `edge` position.
For an angular relationship, set `reversed` to select the opposite orientation.
Omit `line_constraints` to keep existing relationships on unchanged positional geometry and on named construction lines or fixed rectangle sides.
After replacing a referenced polygon, contour or open path, supply the relationships with the intended segments or an empty array to clear them.
The CLI rejects an ambiguous replacement before applying the batch.
`cad inspect <component.xml>` returns the owning revision, named parameters and editable Sketch records from the current saved or live authoring capture.
Add `"op":"upsert_cad_sketch"` to a returned Sketch record to use it in a revision-checked edit.

Use `create_cad_profile_from_paths` to close an existing Sketch outline through a grouped edit.
Pass the Sketch ID, the open path IDs, and a destination of `{"kind":"profile","id":"plate"}` or `{"kind":"cutout","profile":"plate"}`.
The operation consumes only the listed paths and preserves their exact arcs and compatible coordinate expressions.
Studio's Create Profile from Paths action uses the same outline recognition.
A cutout must be strictly inside the enclosing profile, disjoint from its existing cutouts, and within its cutout limit.
Open or ambiguous outlines and paths referenced by line relationships are rejected before anything is written.

Use `add_cad_sweep` to create an extrusion or revolution from an explicit Sketch and profile.
Use `add_cad_boolean_sweep` to append an extrusion or revolution to an existing CAD Solid with mode `add`, `cut`, or `intersect`.
The Boolean operation binds the Component Sketch to the target Solid's current local pose.
Revolutions select an in-plane axis, an optional signed axis offset as a length expression, and a positive angle in degrees up to 360.
Studio and the CLI start at the Sketch origin when no offset is chosen.
`set_cad_sweep_operation` updates the existing operation's dimensions or revolution axis while retaining its profile and operation type.
Extrusion depth is signed relative to the Sketch normal and must have a magnitude of at least 1 µm.
`cad inspect <component.xml> --solid <id>` reports the operation's Sketch, profile, Boolean mode and sweep dimensions.
For example, the following ordered edits can be sent with the owning definition and its revision.

```json
[
  {"op":"set_component_cad_parameter","name":"thickness","expression":"8 mm"},
  {"op":"upsert_cad_sketch","sketch":"section","label":"Turned Section","plane":{"kind":"principal","plane":"xy"},"profiles":[{"id":"wall","exterior":{"kind":"rectangle","center":["4 mm","12 mm"],"width":"thickness","height":"6 mm"}}]},
  {"op":"add_cad_sweep","solid":"spacer","feature":"turned-wall","sketch":"section","profile":"wall","operation":{"kind":"revolve","axis":"x","angle_deg":360}}
]
```

Use `add_cad_extrusion` as a shortcut when the initial Solid needs only one new profile on a principal plane.
Use `set_cad_feature_lengths`, `set_cad_feature_suppressed` and `remove_cad_feature` to change the ordered history of an existing local Solid.
`cad inspect --solid` lists the feature's `editable_lengths`, including the field, authored expression and resolved metres, and `used_by` lists dependent patterns and mirrors.
Send the owning definition's revision and a Solid-local `solid` and `feature` ID.
For example, set a hole's diameter with the following edit.

```json
{"op":"set_cad_feature_lengths","solid":"deck","feature":"mount","lengths":[{"field":"hole_diameter","expression":"10 mm"}]}
```

In an ordered group, suppress copies before their source and restore the source before its copies.
To remove a source, remove all dependent copies earlier in the group.
Studio rebuilds the exact candidate before applying the group and keeps the source unchanged if validation fails.

Use `place_component` in the containing definition to add an occurrence with its own ID, position in metres, and XYZW orientation.
The Component path is relative to the Project and must name a declared owned definition.
Several placements can use the same Component, including a Component whose Solid is created in the same group.
Use `place_library_component` with the same placement fields and an `alias` returned by `project pin` to place a Component from the installed snapshot.
Use `replace_component` with the eligible direct occurrence `id`, a declared Project `component` path and `component_if_revision`.
Use `replace_library_component` with the same occurrence ID and revision field and an installed Project `alias`.
Read a Project definition's revision with `project revisions` and use `project apply --dry-run` to check the entire grouped replacement before applying it.

Use `move_component` to give a direct System occurrence an absolute position and XYZW orientation.
Bodies already connected to the occurrence move with it according to the same placement rules as Studio.
Use `align_origins` with a `fixed` occurrence, one or more IDs in `moving`, and an `axis` of `x`, `y` or `z`.
The optional signed `offset_m` places the moving origins at that distance from the fixed origin along the selected axis.
Alignment keeps rotations and positions on the other axes and rejects a move that would also shift the fixed reference.

Use `align_to_plane` to align one or more parts against an exact planar face in a System or Component.
The `fixed` and `moving` references each contain a `ray` with the same Solid-local fields as `cad measure`.
Use an occurrence path such as `chassis/deck` for a placed Solid, or its ID for a Solid owned directly by the definition being edited.
Use one surface point per moving part and aim the fixed ray at the interior of a planar face.
The optional signed `offset_m` follows the fixed face's outward normal and defaults to zero.
An earlier placement edit in the group can move a referenced part, and the ray still addresses the same point on the Solid.
The operation preserves rotations, includes connected bodies that must move, and rejects an alignment that would shift the fixed reference.

```json
{
  "op": "align_to_plane",
  "fixed": {
    "ray": {"solid": "chassis/deck", "origin_m": [0, 0, 0.1], "direction": [0, 0, -1]}
  },
  "moving": [
    {"ray": {"solid": "bracket-left/plate", "origin_m": [0, 0, 0.1], "direction": [0, 0, -1]}},
    {"ray": {"solid": "bracket-right/plate", "origin_m": [0, 0, 0.1], "direction": [0, 0, -1]}}
  ],
  "offset_m": 0.008
}
```

Pass `owner_if_revision` alongside a reference's `ray` to check the owning definition's revision from `cad inspect` or `cad measure`.
For an imported STEP or STEP-based Solid, `asset_input_sha256` can also check the exact input reported by `cad measure`.
Existing CAD in a grouped edit uses the candidate geometry after source edits, including Solids created or modified by that group.
Use `project apply --dry-run` to validate the references and the resulting placements before committing the group.
An `attach_rigid_at_current_pose` operation in the group uses the aligned placement.

Use `set_mount` with `id`, `body`, `position_m` and `rotation_xyzw` to author a Solid-local Mount in an Integrated Component.
For a CAD-linked Mount, use `stock_face` with `base`, `side`, `anchor_m` and optional `offset_m` in place of `position_m`, with the same `id`, `body` and `rotation_xyzw`.
The anchor uses the two remaining Solid axes in X/Y/Z order, and the offset follows the outward normal.
Use `expose_mount` with `id`, `child` and `mount` to expose one accessible Mount from a direct child in a Composite Component.
Use `system inspect` to inspect the Mounts available through direct System children, with their exact Solid addresses and local and System poses.

Use `add_joint_at_current_pose` to create a Joint between two local Solids in an Integrated Component.
Give it a stable `id`, the `reference` and `connected` Solid IDs, and the `anchor_m` position in the Component frame.
The operation preserves the authored Solid poses and uses them as zero travel.
For a rotational or linear Joint, specify a nonzero Component-local `axis` and optional ordered limits that include zero.
Use `limits_deg` for rotation and `limits_m` for translation.
A fixed Joint uses `"motion":{"kind":"fixed"}`.
The optional `collide` field defaults to `true`.
Geometry authored earlier in the same group can supply the two Solid IDs.
In Studio, open the Component's Mechanics tab and choose Joint to inspect these same roles and the Component-local axis with a marker in the viewport.

```json
{"op":"add_joint_at_current_pose","id":"hinge","reference":"base","connected":"leaf","anchor_m":[0,0,0.008],"motion":{"kind":"rotational","axis":[0,1,0],"limits_deg":[-45,90]},"collide":false}
```

Use `set_joint_travel` to set the initial coordinate and limits for an existing moving Joint.
Use `initial_deg` and `limits_deg` for rotation, or `initial_m` and `limits_m` for translation.
Omit the limits to make travel unrestricted.
This keeps the authored Solid poses and Joint reference frames at their zero references.
Preview the group to catch cycles and frame conflicts in Projects that reuse the Component.
Use `set_joint_actuation` with `motor.kind` set to `enabled` to configure the simulated motor, or `disabled` to remove it explicitly.
Motor effort and speed use N m and rad/s for rotation, or N and m/s for translation.
Optional `response` values describe the input-side motor and transmission, and optional `servo` values tune the closed-loop model.
`project edit-schema --grouped` describes all fields.

```json
[
  {"op":"set_joint_travel","joint":"hinge","travel":{"kind":"rotational","initial_deg":30,"limits_deg":[-40,80]}},
  {"op":"set_joint_actuation","joint":"hinge","motor":{"kind":"enabled","maximum_effort":4,"maximum_speed":12,"maximum_w":16,"idle_w":0.5}}
]
```

Use `set_joint_mechanics` to configure the passive spring, damping, friction and optional compliant stops on a moving Joint.
Use metres or radians for rest and stop margin, and newtons or newton-metres for effort.
The rest coordinate must fall within any hard travel limits.
Set `mechanics.kind` to `disabled` to remove those passive coefficients.

Use `set_contact_sensor` to create or update a sensor on a local Solid, optionally paired with a second Solid.
Its timing fields use nanoseconds.
Set `force` to an axis and force range in newtons for a force sensor, or omit it for binary contact.
Use `set_button_contact_mapping` to connect a paired binary contact sensor to a public output of the Component's existing Driver.
The edit verifies the local sensor and preserves mappings on other ports.
Check or run the System to verify the Rust port contract.

The switch in Button Indicator uses all three edits after the plunger Joint is defined.
Apply them in order in the same Component batch.

```json
[
  {"op":"set_joint_mechanics","joint":"slide","mechanics":{"kind":"enabled","rest":0,"stiffness":200,"damping":2,"maximum_effort":5}},
  {"op":"set_contact_sensor","id":"switch","body":"plunger","against":"contact_pad","period_ns":8000000,"freshness_ns":12000000,"power_w":0.01},
  {"op":"set_button_contact_mapping","port":"button.pressed","sensor":"switch"}
]
```

Use `attach_rigid_at_current_pose` with a stable attachment ID and two included Solid addresses such as `chassis.solid:deck` and `motor.solid:housing`.
The same operation accepts two direct child public Mounts such as `chassis.mount:motor_socket` and `motor.mount:base`.
The Attachment stores their names and a relative Mount offset while preserving the reviewed current placement.
The attachment uses the final staged placements, keeps both bodies in place, and rejects endpoints that are already connected.
The optional `collide` field keeps contact between attached bodies and defaults to `false`.
Attachments in the group are staged in order within each definition, and the command prepares and acknowledges the endpoint geometry before applying the group.

Use `align_and_attach_mounts` to match two direct-child Mount frames and attach their bodies in the same edit.
The parent stays fixed and the attached Component moves with any bodies already connected to it.
Optional `flip` reverses the facing direction about the parent Mount's X axis, then `twist_deg` rotates about its Z axis.
The frames are matched without additional rotation when both options are omitted.

```json
{"op":"align_and_attach_mounts","id":"hub_to_shaft","parent":"motor.mount:shaft-seat","attached":"hub.mount:bore"}
```

Use `cad attachment-fit` on saved System source to check the gaps and interference at its rigid connections.
Use `detach_attachment` with an existing attachment ID in the owning definition to disconnect it while keeping both Components at their authored poses.
A grouped edit can detach a connection and author new rigid connections in the same transaction.
Each pair includes `parent_offset` and `attached_offset` in the corresponding Solid or Mount frame.
To adjust one of them, use `set_attachment_offsets` with the local attachment ID in the owning definition and the new offset using the same JSON fields.
Omit an offset to retain it.
The operation preserves the parent placement and moves the attached group as Studio would.
It rejects changes that would move the parent or split a constrained mechanism.

## Hardware Build

Run `phoxal-studio check <project> --physical` to compile-check the selected hardware Driver packages, Controller, Behaviors and typed connections for the System's authored Rust target.
A Project selects its owned System, and an explicit Scene checks each executable System against its own selected Host target.
The first check prepares the required build environment and reports preparation on standard error.
The Linux check also reports declared target runtime APT requirements.
Hardware packages can declare a public Rust type with `package.metadata.phoxal.hardware.provider` in Cargo.
Studio checks that the declared provider implements the SDK's hardware contract with the Component's exact shared Ports.
Driver initialization and activation belong to Hardware Test.

Run `phoxal-studio build <project> --physical --output <new-directory>` to export the saved System for its selected Development Host.
The command accepts a saved System XML file or a Project with one owned System, including a Project that opens a Scene.
The first build prepares the required build tools and target libraries automatically.
Hardware Check and Build use the saved Project's Raspberry Pi OS package lock when a Driver declares target build packages.
With `--release-ready`, the sealed candidate preserves that exact package selection for release creation.
The Development Host runtime package list describes what must be installed before Hardware Test.
The managed builder compiles the authored hardware Driver Providers and the wired Controller and Behaviors for the selected target.
The export supports hardware Providers using GPIO, serial input, addressed DDSM115 status queries, and deadline-bound DDSM115 velocity grants.
Hardware Providers receive the Component's authored settings with any override for that System occurrence.
The Development Host validates captured values against the Rust type, field units and ranges during cold preparation before activation.
It writes `application`, `Cargo.lock` and `hardware.json` together and returns the schema 1 manifest as JSON.
The output directory must be new.
The Build leaves the candidate inactive until Hardware Test starts it.

Use `phoxal-studio host bindings <project>` to inspect each Driver's authored physical requirements and selected Host.
Each resource names its scoped Component interface and references the group of reachable authored Host interfaces.
Shared buses are listed once, and each endpoint retains its own interface kind across adapters.
The installed Development Host owns the selection of physical device paths.

For a GPIO System, export the occurrence requirements and reachable connector names with `phoxal-studio host gpio-requirements <project>`.
Save that JSON and copy it to the Linux development computer.
Run `phoxal-host gpio inventory` there to list GPIO chips with their labels and the offsets, names and usage of their lines.
Use the board wiring and the inventory to record a local selection for every requirement, including the safe value of each output.
Run `phoxal-host gpio review <requirements.json> <bindings.json>` to check those selections against a fresh inventory.
The report is a read-only snapshot.
Host identity, target compatibility, Provider direction and exclusive line acquisition still need verification before an application can run.
See the [GPIO LED bench](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/hardware-benches/gpio-led-bench/README.md#review-the-led-line-on-the-development-host) for the binding file format.

For an RS485 System, save the output of `phoxal-studio host serial-requirements <project>` and copy it to the Linux Development Host.
Run `phoxal-host serial inventory` on that Host to list serial devices with names under `/dev/serial/by-id` or `/dev/serial/by-path`.
Use an identity by ID to select the adapter itself, or an identity by path to select a fixed physical port.
Choose one device and one reachable Host interface per bus, even when several Driver occurrences share that bus.
Each device can be selected for only one bus.
This example shows the local binding format for Robot V1.

```json
{
  "schema": 1,
  "target": "jetson_orin_nano",
  "host": "jetson/host",
  "bindings": [
    {
      "bus": "jetson/usb",
      "interface": "jetson/usb",
      "device": "by-id/usb-example-adapter"
    }
  ]
}
```

Replace the example device identity with the identity from the Host inventory.
Run `phoxal-host serial review <requirements.json> <bindings.json>` to verify the selections.
The `review_only` report lists each selected device, its current kernel node and the Driver requirements on that bus.
The review reads device metadata.
With the robot in a safe bench setup, run `phoxal-host serial check-access <requirements.json> <bindings.json> --allow-open` as the account that will run Hardware Test.
Opening a port may change its modem control signals.
The check confirms the same device identities while holding every selected port and returns `access_verified` after releasing them.
It sends no bytes and preserves the port settings.
Check access with any other program using the ports closed, since an application can already have an unlocked descriptor open.
To use a receive-only RS485 bus during Hardware Test, bind the authored requirement with `Grants::serial_input` in the Hardware Provider.
The active Provider reads at most 256 bytes per call and receives zero immediately when there is no data.
Receive-only operation currently admits one Driver requirement per bus.
Add a `baud` field to the Host-local selection for each bus, using 9600, 19200, 38400, 57600, or 115200.
The Host configures 8N1 without flow control at activation, discards bytes queued before activation, and restores the original tty configuration on Stop, fault, or expiry.
Launch a local candidate with `--serial-bindings <file>` and include `--gpio-bindings <file>` when it also declares GPIO.
The same options apply to the enrolled Host service.
Preparing a serial candidate opens its selected ports, which can change modem control signals.
Use a bench setup suitable for opening the selected devices.

For DDSM115 status queries, add `"baud": 115200` and a `ddsm115_stations` array to the local bus selection.
Each station entry contains the Driver's `occurrence` path, the authored `requirement`, and the already commissioned `address`.
For example, the following array shows a two-wheel System with addresses 1 and 2.

```json
[
  {"occurrence": ["left_drive"], "requirement": "serial", "address": 1},
  {"occurrence": ["right_drive"], "requirement": "serial", "address": 2}
]
```

The actual addresses come from the bench setup, and each authored requirement on the bus needs a unique station selection in the supported range from 1 through 199.
A hardware Provider can take that grant with `Grants::serial_query` and poll it during an active test.
The first poll queues the fixed status request, and subsequent polls return a verified reply once it is available.
Drivers should poll at least every 10 ms while awaiting a response.
The Host allows one request in flight per bus, limits requests to one every 2 ms, and faults the test on an invalid reply or a 40 ms timeout.
Each returned sample carries the request time on the hardware test clock as a conservative bound for freshness calculations.
See the [Waveshare communication protocol](https://www.waveshare.com/wiki/DDSM115#Communication_Protocol).
Commissioning motor addresses and modes remains part of the physical bench setup.

To grant velocity control to a station, set its Host-local `max_rpm` from 1 through 200 and use `Grants::ddsm115_drive` in the Provider.
The Host requires recent checksum-verified velocity-mode feedback with no reported faults before it sends a nonzero demand.
The Provider includes an exclusive deadline with every nonzero demand.
The Host supports up to two motion-enabled stations per bus and reserves a braking slot for each.
The default 12 ms response window requires more than 45 ms for a new demand on a two-station bus.
After measuring the commissioned adapter and stations, record the bounded response window in the local bus selection as `ddsm115_reply_timeout_us`, from 2000 to 12000 microseconds.
At 3000 microseconds, the two-station bus requires more than 18 ms for a new demand and reserves 12 ms for braking.
The physical DDSM115 Provider rejects incompatible timing during Prepare before initiating serial I/O.
An acknowledged same-speed demand can be renewed without a new speed frame while there is fresh mode feedback and time to preserve the braking slots.
The Host rejects insufficient lifetime and stops scheduling normal requests when needed to preserve the braking slots.
Setting zero requests braking.
Expiry, Stop, and resource failure all trigger Host-owned braking when a station may be moving.
The Host checks for a valid reply and reports a fault when braking is unconfirmed.
The reply confirms protocol communication.
Measure actual wheel stopping behavior and adapter timing in a controlled hardware session.

Use `phoxal-studio host requirements <project>` to produce a schema 1 JSON request for the saved System's selected Raspberry Pi or Jetson target.
The CLI resolves declared runtime APT requirements from the target-filtered hardware Driver, Controller and Behavior graph.
Both `host requirements` and `host verify` prepare the managed builder on first use and send preparation progress to standard error, leaving the JSON response on standard output.
On the Linux Development Host, pass the request to `phoxal-host inspect` through standard input.
It reports the OS, native Debian architecture, and each requirement's installed, missing, wrong-version or wrong-architecture state.
Save the JSON response and run `phoxal-studio host verify <project> --report report.json` to compare it with the saved System's current target and runtime requirements.
The command emits the admitted package report as JSON and succeeds when the native architecture matches and every required package is installed.
An admitted report with unavailable inventory or unmet requirements still emits JSON and returns a failure status.
Invalid or mismatched reports return a diagnostic.
Package installation stays with the developer.

On Linux, use `phoxal-host candidate stage <candidate-directory> <private-host-store>` to verify and store a hardware test candidate.
Create the store outside the Project with permissions `0700` under the development Host account.
The input directory contains `application`, `Cargo.lock` and a schema 1 `hardware.json` manifest of kind `hardware_application`.
The manifest records the System UID, source revision, target profile, runtime APT selectors, scoped GPIO requirements, authored RS485 buses when present, and each file's size and SHA-256 digest.
Staging returns the canonical manifest's digest as the candidate ID and keeps the application inactive.

Use `phoxal-host candidate inspect <private-host-store> <candidate-id>` to reverify the stored files and check installed packages against that exact candidate.
The JSON includes the candidate ID and the observed package inventory.
The command exits successfully when the native architecture and all declared packages match.

Run `phoxal-host candidate prepare <private-host-store> <candidate-id> --gpio-bindings <file>` on the Development Host to verify cold initialization for a GPIO candidate.
Install the updated `bubblewrap` package from the Host OS repository and use a kernel that supports Linux user namespaces and closing inherited descriptors on exec.
The command checks the Host OS, package architecture and required package versions, then resolves the candidate's selected devices against the current inventory.
It initializes the application with Driver I/O disabled, stops it, and releases every reservation.
Success is reported as `cold_initialization_verified` with the number of initialized slots.

Run `phoxal-host candidate run <private-host-store> <candidate-id> --gpio-bindings <file> --activate-for-ms <duration>` to authorize a local GPIO hardware test for a specific duration in milliseconds.
The Host initializes the candidate cold, then activates it and runs the authored Driver, Controller and Behavior cadences.
The Host account admits one candidate at a time across its stores.
Press Ctrl-C to stop the test early.
Duration expiry, Stop and a callback fault all release the GPIO lines and attempt to restore every configured safe output.
Each GPIO demand also has its own exclusive deadline.
The Host restores the configured safe value when a demand expires, and the active test retains its GPIO reservation.
A clean stop returns the stop reason and the counts of completed schedule boundaries and callbacks.
Use the same Studio and Development Host versions when building and running a candidate.
Studio also exposes the enrolled Host workflow under **Test → Hardware**.

### Review a native USB device on the Development Host

Run `phoxal-host usb inventory` on Linux to read the USB locations and cached device descriptors.
The location identifies the Host controller, its USB root hub version, and the chain of connector numbers.
Use that location with the vendor ID, product ID, and serial from the output.
For a device without a reported serial, omit the serial field.
Use a separate identity for each explicitly approved boot or operating mode, including its observed connector location.
A USB address under `/dev/bus/usb` describes the current enumeration.

Save the selection as a Host-local JSON file in this format.
The example values describe a USB device attached to the first connector of a USB 2 root hub.

```json
{
  "schema": 1,
  "identities": [
    {
      "location": {
        "controller": "pci0000:00/0000:00:14.0",
        "root_hub_version": "2.00",
        "port_chain": "1"
      },
      "vendor_id": "0403",
      "product_id": "6001",
      "serial": "example-device"
    }
  ]
}
```

Run `phoxal-host usb review <selection.json>` to verify that exactly one attached device matches.
The Host reads kernel metadata without opening the USB device or initializing vendor software.
Run `phoxal-host usb check-access <selection.json> --allow-open` as the account that will run Hardware Test to verify permission to open the matched Linux USB device.
The check pins the character-device inode, verifies the kernel's USB mapping around the open, and takes the Phoxal advisory reservation.
It releases the descriptor and reservation before reporting `access_verified`.
The check sends no USB transfers.

Run `phoxal-studio host usb-requirements <project>` to see which authored USB interfaces the candidate requires.
Save a Host-local binding file with `schema: 1` and the exported `target` and `host` values.
Under `bindings`, provide one entry per required `host_interface` and put the reviewed selection object under `selection` in that entry.
Pass the binding file as `--usb-bindings <file>` to `candidate prepare`, `candidate run`, or `service serve` for an enrolled Host.

During preparation, the Host reviews the selected device and binds the Driver's logical grant.
At activation, the Host opens and verifies the current device and holds its reservation.
The Driver can obtain the reserved descriptor through `Grants::usb_device` and `UsbDevice::open` while the test is active.
After a device disconnects, close the vendor handle and its descriptor.
A later `UsbDevice::open` call can acquire the re-enumerated attachment if it matches an explicitly reviewed identity from the same grant.
During the gap, the Provider receives `Error::Unavailable` and can retry on a subsequent callback.
The Host rechecks the kernel mapping and reservation before passing the replacement descriptor.
The Host retires the application and releases the reservation on Stop, duration expiry or a runtime fault.
The physical camera Provider must handle the vendor boot transition and publish the typed sensor output within the active test.

## Enroll a Development Host

On the Development Host, run `phoxal-host enrollment offer <private-host-state> <dns-name-or-ip> <invitation.json>`.
Use the DNS name or IP address by which the workstation will reach this Host.
The command saves the Host identity and prints its SHA-256 fingerprint.

Copy `invitation.json` to the workstation.
In Studio, open **Test → Hardware → Enroll Host…** and select the invitation.
Paste the fingerprint from the original Host terminal into the verification field.
When the fingerprints match, choose **Save Enrollment Request…**.
Studio keeps the private workstation identity in its local profile and shows the request file and workstation fingerprint.
Use **Copy Fingerprint** to share the exact fingerprint with the Host operator.
Reopening the Project after saving a request restores the same approval card and selects the saved workstation identity.
**Hide Request** collapses the card, and **Show Request** brings it back while approval is pending.

From a workstation terminal, the equivalent is `phoxal-host enrollment request <private-workstation-state> <invitation.json> <request.json> --verify-host <host-fingerprint>`.
The command saves the private identity in the supplied directory and prints the workstation fingerprint.

Copy the request file back to the Development Host and compare the workstation fingerprint with the one displayed in Studio or the workstation terminal.
Run `phoxal-host enrollment approve <private-host-state> <request.json> --verify-workstation <workstation-fingerprint>` before the 15-minute invitation expires.
Approval consumes the invitation and adds the verified workstation to the Host's trust list.

Exchange only the invitation and request files.
Keep the private identity directories on the computers that created them.
`phoxal-host enrollment status <private-enrollment-state>` reports the local identity and its saved trust.
`phoxal-host enrollment reset-workstations <private-host-state>` clears approved workstations and pending invitations while retaining the Host identity.

## Check an enrolled Development Host

On the Linux Development Host, create a candidate store with permissions `0700` under the Host account.
Run `phoxal-host service serve <private-host-state> <private-host-store> <listen-ip:port>`.
Use an address reachable from the workstation and keep the service running during inspection and transfer.
The service advertises on the local link when listening on a network address.
Use `--no-discovery` to serve an address through manual connection only.
On an emulated bench, add `--environment emulated` to identify it in Studio.
Use `--environment physical` to declare a physical Development Host.
The environment describes the connected computer, and the System still sets the candidate target.
If you enrolled the Host with a DNS name, supply its reachable IP and port to the commands below.
The client uses the saved DNS name when it verifies the Host certificate.

On the workstation, run `phoxal-studio host status <host-ip:port> --enrollment <private-workstation-state>`.
Use `phoxal-studio host discover` or `phoxal-host service discover` to list addresses advertised on the local network.
The status command authenticates the selected Host using the workstation's saved enrollment.
The JSON response reports the verified Host fingerprint, service version, architecture, operating system, declared environment and hardware sandbox status.
If the operator leaves the environment unset, the inspection reports `unspecified`.
The Host checks the sandbox by running a fixed system program with the same confinement settings used for hardware candidates.
`phoxal-host service inspect <private-workstation-state> <host-ip:port>` provides the same response without the Studio binary.
The Host checks its saved approval list on each connection, so you can revoke or approve workstations while the service runs.
Press Ctrl+C on the Host to stop the service.

On Raspberry Pi OS, install the distribution's `bubblewrap` package if the sandbox check reports a missing launcher.
On Ubuntu 24.04, AppArmor can block Bubblewrap while it configures its private network namespace.
If the sandbox reports `RTM_NEWADDR: Operation not permitted`, check whether Ubuntu's `bwrap-userns-restrict` profile is already loaded.
When absent, the profile is available at `usr/share/apparmor/extra-profiles/bwrap-userns-restrict` inside the [Ubuntu apparmor-profiles package](https://packages.ubuntu.com/noble-updates/apparmor-profiles).
Install and load that profile for the system's `/usr/bin/bwrap` and keep Ubuntu's global user namespace restriction enabled.
Use **Recheck Host** in Studio to verify the result.

## Transfer a hardware candidate

Export the hardware build from the saved Project with `phoxal-studio build <project> --physical --output <new-directory>`.
On the enrolled workstation, run `phoxal-studio host stage <export-directory> <host-ip:port> --enrollment <private-workstation-state>`.
The Host verifies the manifest, application and lockfile, then returns the candidate ID with status `staged`.
The application stays inactive until an explicit hardware test.
If the connection drops, run the same command again.
An identical export returns the same candidate ID.
`phoxal-host service stage <private-workstation-state> <host-ip:port> <export-directory>` performs the same transfer without the Studio binary.

On the enrolled workstation, use `phoxal-studio host check-packages <export-directory> <host-ip:port> --enrollment <private-workstation-state>` to check the stored candidate against the Host's installed packages.
The response contains the same candidate ID, the observed architecture, and the result for every declared package.
A missing or incompatible package returns the report and a nonzero exit status.
`phoxal-host service check-packages <private-workstation-state> <host-ip:port> <export-directory>` performs the same check.

## Prepare a staged hardware test

Start the Development Host service with `--gpio-bindings <file>`, `--serial-bindings <file>`, or both according to the candidate's requirements.
Each file must belong to the service account and have no group or public access.
The Host rereads the files for each preparation.

In Studio, open the Project and select **Test → Hardware**.
**Build Candidate** captures the saved Project System for its configured physical target.
The first build prepares the environment automatically and shows progress and **Cancel Build** in the Hardware Candidate section.
You can build a candidate before connecting a Development Host.
Choose **Find Nearby Hosts**, select the Host, and select **Connect**.
Studio selects a matching enrollment from its local profile when available.
Use **Choose Enrollment…** if you created the workstation identity with the CLI.
If macOS asks for Local Network permission, grant it and search again.
Use **Enter Address…** to provide an IP and port directly, or **Connect** to reuse the Project's remembered address and enrollment.
Studio verifies the enrolled Host identity when connecting and checks that it matches a selected advertisement.
The Hardware page identifies a declared **Emulated Host** or **Physical Host** beside the enrolled connection and identifies the application target under **Hardware Candidate**.
If Studio reports that the hardware sandbox is unavailable, open **Setup details** for the diagnostic.
Use **Recheck Host** after resolving the Host setup.
Use **Transfer Candidate** and **Check Packages** to establish readiness from the selected Host.
**Prepare Test** requires the sandbox check and initializes the candidate with outputs disabled.
**Run Timed Test…** opens the execution mode and maximum duration controls.
**Supervised** is the default and requires Studio to stay connected.
The Host stops the test if supervision expires.
Choose **Autonomous** to let the Host run for the authorized duration if Studio disconnects.
The confirmation button names the mode that will be activated.
Use **Release Preparation** while disarmed or **Stop Test** during activation and execution.
Studio keeps the Hardware destination open until the Host confirms release.
**Stop requested** appears while Studio awaits the Host's release confirmation.
The execution strip keeps the authority mode, connected Host, remaining duration and Stop action visible above the scrolling details.
The countdown uses the Host's remaining-time report, and reaching zero still requires a Host confirmation of release.
If the connection drops during a test, **Hardware state unknown** takes priority and **Last Host report** identifies the previous phase.
Studio marks the cached Host, candidate location and package check as last known until it reconnects.
After reconnection, Studio displays the new Host report and retains any supervision diagnostic under **Supervision details**.

In **Controller**, use **Commands** to select a public input and enter its value.
Studio displays the selected input's delivery contract as One-shot or Continuous.
Set a lifetime from 1 to 1000 ms.
Select **Send Command** during a test supervised by the current Studio window.
A command receipt reports staging for delivery, rejection or an unconfirmed response.
Use Controller outputs to look for an application-published acknowledgement or observation when the application exposes one.
After the test ends, Studio retains the last command receipt alongside the Host's release report.

Use **Outputs** to inspect a public State or Event on the current test.
Studio opens this view by default when the Controller publishes public outputs.
It shows each State's value, publication time and validity deadline, and identifies values as live, stale or retained after Stop.
The Event view lists recent publications newest first and reports how many older Events were dropped.
Output inspection is read-only and available to other enrolled workstations.
When a test has both views, switch between **Outputs** and **Commands** without losing the command draft.

Run `phoxal-studio host hardware prepare <candidate-id> <host-ip:port> --enrollment <private-workstation-state>`.
The command returns the test ID as soon as the Host accepts preparation.
Run `phoxal-studio host hardware status <host-ip:port> --enrollment <private-workstation-state>` to see whether initialization is preparing, ready, or faulted.
A ready test has initialized its application and reserved the selected resources with Driver I/O disabled.
The Host releases the preparation after two minutes or when it detects that the workstation's approval has been revoked.

Run `phoxal-studio host hardware ports <test-id> <host-ip:port> --enrollment <private-workstation-state>` to inspect the prepared test's public Controller contract.
It lists each supported inline port's public name, Command, State or Event kind, and Rust payload shape, including nested fields and quantity units.
Command inputs also list their delivery contract.
Rebuild existing candidates with the current SDK before preparing them on the updated Development Host.
The catalog is read-only and requires the exact test ID.
If the test failed before initialization, inspect Hardware Test status for its diagnostic.

Run `phoxal-studio host hardware observe <test-id> <port> <host-ip:port> --enrollment <private-workstation-state>` to read a public State or Event output.
Any enrolled workstation can observe the current test, including while another workstation supervises it.
The Host retains the latest State and up to eight Events per output in memory.
Reading an output leaves its samples available for the next request.
The reply gives the value published by the Controller, the run and Host generation, and the publication time and validity deadline in nanoseconds since execution started.
The output's authored contract determines whether its value is a requested target, a measurement, or another application value.
An empty sample list means the Host has no captured value for the output.
State becomes stale at its validity deadline or when execution ends.
The `evicted` count applies to older Events on the requested port, and `capture_omitted` reports transfers missed across the test's public outputs.
The last samples remain available after Stop until the Host accepts another test or the service restarts.

To run a ready test under supervision, run `phoxal-studio host hardware supervise <test-id> <host-ip:port> --enrollment <private-workstation-state> --for-ms <duration>`.
The duration is a maximum in milliseconds.
The process keeps the test authorized and reports the final state when the Host confirms release or a fault.
The Host expires authority after two seconds without a valid renewal.
Status requests are read-only and reconnecting does not renew or restore authority.

Add `--stdin-commands` to send commands from the process that owns supervision.
Send one JSON object per line, using a public Command name and payload shape from `host hardware ports`.

```json
{"id":1,"port":"set","ttl_ms":700,"value":{"on":true,"effect_ms":250}}
```

The Host applies the compiled Controller input's delivery contract, which `host hardware ports` reports as `continuous` or `discrete`.
The lifetime is 1 to 1000 milliseconds and begins when the command enters the supervisor.
The Host preserves that deadline across transport and forwarding.
For `SetLight`, `effect_ms` selects the output duration within that limit.
Stdout reports JSON receipts for processed commands, followed by the Host's final status.
`staged` means the runtime accepted the typed value for delivery.
Use `rejected` and `unconfirmed` receipts to diagnose failed admission or missing confirmation, and use the exact Host test status to check release.
Closing stdin ends command input while supervision continues up to the authorized test duration.

To authorize autonomous execution, run `phoxal-studio host hardware activate <test-id> <host-ip:port> --enrollment <private-workstation-state> --autonomous-for-ms <duration>`.
The duration is in milliseconds and the test continues on the Host if the workstation disconnects.
Check status to see when the Host has activated the test and whether it has stopped or faulted.
A completed test reports its stop reason, schedule boundaries and callback count.

Run `phoxal-studio host hardware stop <test-id> <host-ip:port> --enrollment <private-workstation-state>` from the workstation that prepared the test.
Check status again until it reports `stopped` to confirm that the Host released the resources.

## Control live simulation

Run `phoxal-studio studio run inspect` for the open Project to read its free simulation status, captured Run identity and generation, and logical tick and time.
Use `--project` or `--session` to select an open checkout explicitly.
Use `studio run start|pause|resume|step|reset|stop --if-state <state_revision>` with the revision returned by inspection.
From a saved Component or System, Start opens and runs a temporary Simulation preview on Default ground.
Save any source edits before starting directly from Design.
From an open Scene, Scenario or temporary preview, Start saves the current setup and prepares its simulation.
The preview reports the authored subject as its entry and sets `temporary_preview` in the Run report.
Use the same Project or session to pause, step, read observations or capture the viewport while the preview is open.
Return to source before editing the Project through the CLI.
Studio prepares any required environment as part of Start and reports that work in the live Run status.
Step requires a paused simulation and advances one logical tick.
Reset uses the captured setup and creates a new generation.
Action replies confirm acceptance and report any pending transition.
Inspect again to see the resulting state or a preparation error and to get the revision for the next action.
Use `studio run --help` for the command details.

Run `phoxal-studio system ports <system.xml>` and look under `controller_ports` for public names, payload types, and command delivery modes.
Address a public Controller port by its independent Scene occurrence and public name, such as `rover.drive` for an export or `strip.set` for the light panel's executable Controller.
With a free Scene running, use `phoxal-studio studio run port send --if-state <state_revision> --input command.json --valid-for-ms 500 rover.drive` and add `--continuous` when the port reports continuous delivery.
The requested validity is 1 to 1000 logical milliseconds and must exceed the captured Scene step.
A `staged` receipt gives the Run, generation, and deadline for the accepted command.
Check public State, Events, or measured feedback to verify its effect.
Use `phoxal-studio studio run port read --if-state <state_revision> rover.odometry` for the latest public State.
Add `--event` to take the next unread publication from a public Event port in the active Run.
Each public Event queue keeps the eight newest unread publications if the Controller publishes faster than the client reads.
An empty sample is `null`, and a returned sample includes publication and validity timestamps with its typed JSON payload.

Use `phoxal-studio studio run observe --target rover/left-wheel` to read a published pose, scalar signals, or a sensor reading by exact occurrence address.
Target an independent System to read its estimated draw for the last completed interval and cumulative consumed energy.
Target an actuated Joint, such as `subject/left_drive/axle`, to read the last interval's command target, effort, mechanical work, and electrical energy.
A null actuation target shows that the actuator had no active command during that interval.
The same query reads the visible Scenario test capture, including its retained final state.
The response identifies the simulation, Run generation, configuration, tick, and logical time.
Sensor readings include sampling, delivery, and expiry times plus their validity.
An unavailable reading carries a null value.

Use `phoxal-studio studio run diagnostics --limit 50` for recent Driver logs, Host faults, and execution diagnostics.
Filter by an exact `--host` and an inclusive logical time range with `--from-ns` and `--to-ns`.
Use `--port rover.drive` to see transfers involving a public Controller address.
The response reports the number of matches, whether results were truncated, and eviction counts for the bounded history.

Use `phoxal-studio studio run camera capture --sensor rover/camera/rgb --output frame.png` to save the latest fresh frame from a simulated camera.
The JSON response identifies the sensor, resolution, intrinsics, and timing.
RGB saves as 8-bit sRGB, and depth saves as 16-bit millimeters with zero for no return.
Depth captures include `depth_returns.valid_pixels` and `depth_returns.total_pixels` for the whole frame.
The sensor Inspector and expanded camera window show the same depth coverage separately from frame freshness.
Choose a new filename for each export.
Observation and camera commands can read a paused Run without advancing it.
