# Imported geometry

A Solid can reference a local GLB mesh or use a package-owned STEP as the base of its CAD history.
Both references resolve relative to the Integrated Component that owns the Solid.
GLB declares its source axes and unit scale.

```xml
<solid id="housing" geometry="glb" asset="assets/housing.glb"
       scale="1" up="+Y" forward="+Z" collider="convex"
       mass="1" center="0 0 0" inertia="0.01 0.01 0.01 0 0 0"/>
```

`scale` converts source positions into metres exactly once.
The up and forward axes must be orthogonal and form a proper right-handed basis.
The canonical model uses X-forward, Y-left and Z-up.
Source opening validates references without decoding assets, building Drivers or constructing physics.

Studio owns bounded byte capture, CPU mesh/material preparation and qualified collision and mass computation.
The shared execution modules prepare the same physical geometry for desktop and headless Runs.
Only the GUI feature owns rendering and native asset-editor selection.
A captured Run retains actual asset bytes and decoder identity; source refresh cannot replace its geometry.
Missing or changed source cannot silently fall back to an obsolete derived mesh cache.

## STEP

In Component Design, choose **Solid → Import** and select a STEP containing one closed Solid.
Studio frames the first Solid as a preview and shows the file name with **Place** and **Cancel**.
Click in the viewport to place it at the indicated position, or use **Place** to accept the current preview.
The CAD Timeline shows a **STEP base** for the new Solid, ready for supported native features such as Hole.

The authoring transaction retains the original STEP bytes as a package-owned, content-addressed asset referenced by the Solid's `<cad><step …/></cad>` base.
Studio uses the embedded units and preserves the STEP origin and axes, interpreting +X as forward and +Z as up.
Studio tessellates the CAD model for display and prepares convex collision separately.
Calculated mass, center of mass and inertia come from the CAD boundary representation and the authored physical material.
Use **Physics** for measured mass properties on purchased hardware.
Use **Replace geometry…** to review a newer external STEP as the base.
See [building the STEP importer](../crates/geometry/native/README.md) to make the worker available.

For a closed Project, preview a new Solid from the CLI using its owning Integrated Component definition.
The preview reports the Solid-local bounds, derived mass, placement, candidate revision and review token.
The optional `--position-m` and `--rotation-xyzw` arguments position the Solid relative to its Component.
They default to the Component origin and identity rotation.
Set `review_token` to the returned token and repeat the same command to save the definition and asset together.
When the Project is open in Studio, use **Import** in the Solid toolbar to add the new Solid.

```sh
phoxal-studio cad import component.xml --solid plate --with supplier.step --name "Supplier plate"
phoxal-studio cad import component.xml --solid plate --with supplier.step --name "Supplier plate" --accept "$review_token"
```

**Place & attach…** checks exact STEP geometry at the position you confirm.
Studio attaches a unique pair of touching bodies when at least two distinct headed screws seat on one body and engage both bodies' bores without interference.
The screws can be placed separately or modeled as closed solids inside either of the two STEP assets.
Screws inside a STEP asset remain part of that imported Solid.
A single seated fastener, competing body pairs, or an inconclusive inspection opens the body chooser.
Studio saves the relative pose and attachment in one undo step.
The check runs during placement, and saved attachments continue to use their recorded endpoints.
After an attached asset changes, Studio lets you check the fit and acknowledge the revision.
The advisory warning is available in the Run inspector and headless setup results.

Physics preparation distinguishes visual geometry from collision geometry and qualified mass properties.
A rendered mesh alone does not prove collision or dynamic-body fidelity.
See the [GLB import contract](GLB_IMPORT.md) and [physical models and limits](PHYSICAL_MODELS.md).

A **Fixed triangle mesh** preserves the imported mesh's concave surfaces for test terrain and other fixed world fixtures.
Use manual mass and place the single-Solid terrain Component as Fixed in its Scene.
Adjacent triangles share welded edges to reduce spurious contacts at seams.
The shape uses the Solid's physical material and is limited to 250,000 triangles per mesh and a million terrain triangles per world.
See the [continuous pitch ramp](https://github.com/phoxal/library/blob/741c491df9feb9c0f8b9f60ce78bc9318c3ec76e/components/fixtures-and-terrain/continuous-ramp/README.md).

## Authored CAD

The schema 1 Solid below models a centred box with two through holes along its local Z axis.
Feature IDs are local to the Solid.
Bare dimensions and hole centers use metres in XML.
Hole diameters and blind depths accept units and Solid-local length expressions.

```xml
<solid id="adapter" geometry="cad">
  <cad>
    <box id="plate" size="0.06 0.03 0.012"/>
    <hole id="shaft" center="0 0" diameter="0.01" depth="through"/>
    <hole id="bolt" center="0.02 0.005" diameter="0.004" depth="through"/>
  </cad>
</solid>
```

Save changes to the feature dimensions in the source XML and prepare a fresh Run.
The Open Cascade worker evaluates the base and its ordered bores into exact geometry for display, mass properties, and inspection.
Bores must clear the outer boundary and each other.
`side` selects the Solid-local signed side and defaults to `+Z`.
Enter `center` on the two remaining axes in XYZ order, for example X and Y for `+Z`, or Y and Z for `+X`.
Through holes must cross one uninterrupted thickness with flat entry and exit.

To leave a flat floor, use a finite depth, for example `<hole id="recess" center="0.02 0" diameter="4 mm" depth="3 mm"/>`.
The blind hole enters through a surviving planar base face on the specified side.
The Solid must have uninterrupted material through the requested depth and beyond its floor.

To use an existing STEP part as the base, replace the `<box>` element with a `<step>` element.

```xml
<step id="plate" asset="assets/plate.step"/>
```

Use a package-owned file containing one closed solid.
The base retains the embedded STEP lengths, origin, and axes, and the source file stays intact.
A STEP base supports the same through and blind hole checks.
A feature that fails to rebuild prevents a fresh Run and identifies the failing feature in its diagnostic.
Each Run captures the base revision and the evaluated geometry.
An active Run retains its captured mesh when the base or features change.
The current physics path uses a convex hull, which fills the bores for contact.
Dimension-driven sketches are edited in the Design viewport.

## Create and edit a Component Sketch

Open an editable integrated Component in Design and choose **Solid → Sketch** in the CAD command bar.
Choose a principal plane or **Custom** in the Sketch Palette.
Enter the custom origin and XYZ rotation in the Component's frame.
Use the drawing tools to draw rectangles, circles, or closed outlines made of straight lines and circular arcs.
The Sketch can contain several closed profiles, each with its own ID.
Select a profile in the viewport or in the palette to edit its dimensions and, for polygons and contours, its vertices or segments.

Choose **Add Cutout** to define an opening inside the selected profile.
Choose the opening's shape and dimensions in the same coordinates as the exterior.
Select a cutout in the picker or combined preview to edit or remove it.
Choose **Finish Sketch** to save the Sketch as one Undo action.
A Sketch can also store a named plane with no closed profiles.
Select a saved Sketch in **Structure → Sketches** and choose **Edit Sketch** in the CAD command bar.
Use **Add to Sketches** in Structure to create another Sketch while the existing one is selected.

Select a straight contour segment and choose **Horizontal** or **Vertical** to link the coordinate shared by its endpoints.
Cmd/Ctrl-click two straight segments and choose **Parallel**, **Perpendicular**, or **Equal** in **Constraints**.
The first segment supplies the direction or length, and the second keeps its start point.
Parallel and Perpendicular retain the second segment's length.
Equal retains the second segment's direction.
The second segment needs an independent literal endpoint.
Remove a relationship in the Sketch Palette before changing the topology of one of its members.
Cmd/Ctrl-click two circles and choose **Constraints → Equal** to apply the first selected circle's diameter to both.
Editing either diameter updates both circles, and **Remove Equal** frees them at their current diameters.
If a linked circular cutout touches another boundary, correct the draft in the Sketch Palette before finishing.
Choose **Dimension** to enter a line length in the current display units.
The edit holds the selected segment's start and direction, moves its end, and updates any coordinates linked by horizontal or vertical constraints.
If the end is driven by an expression along the line's direction, edit that expression to change the length.
Dragging a literal coordinate updates the linked points.
Drag vertices and arc through points to position them directly, and hold Alt to move without alignment snaps.
**Insert on segment** splits a line at its midpoint or an arc at its through point.
Turn on **Edit dimension expressions** to edit rectangle or circle dimensions, driving contour coordinates, or arc through points.
The palette shows the available Component CAD parameters and links a dependent contour coordinate to its driving segment and evaluated value.
Switching back to numeric entry preserves a formula until the numeric value changes.
**Finish Sketch** rebuilds the affected CAD Solids before applying a linked Sketch edit.

### Sketch on a local face or modeling reference

Right-click a supported exact planar face on a visible local Solid and choose **Create Sketch on Face**.
Use **Create Sketch on Reference Face** for a supported neighboring shape or temporary reference.
Both commands capture the numerical plane and position in the editable Component's frame.
Review the captured plane, draw the profile, and choose **Finish Sketch**.
Subsequent reference geometry edits leave the captured plane in place.

When editing an integrated Component entered from an assembly, neighboring shapes appear at 20% opacity in the Component's frame.
Use **View → Assembly Reference** to hide or show them for the current occurrence.
Entering an empty Component frames its visible references once their geometry is ready.
Use **View → Frame Assembly Reference** to fit the visible neighbors again.
The neighboring shapes provide a read-only modeling reference.

**View → Load Temporary Reference…** accepts the saved XML of a Component or System outside the active assembly.
Studio places its captured geometry in the active Component's local frame and draws it as a translucent read-only reference.
**Frame Temporary References** fits the displayed references.
Load several definitions together, remove one through **Remove Temporary Reference**, or clear the set.
Loading the same saved definition again refreshes only that reference.
Studio keeps temporary references out of the Project's definitions, dependencies, and simulation.
Choose **View → Measure Distance** and pick two exact surface points on the active design or its references.
The tool supports primitives and prepared CAD or STEP faces, including curved faces, and can copy the distance in the Project's display unit.
Removing a reference used in the current measurement clears its points.

## Extrude or revolve a saved profile

Select a finished Sketch in Structure, then choose **Extrude** or **Revolve** in the **Solid** command group.
Click inside a closed profile in the viewport before or after starting the command, or choose it in **Parameters**.
The viewport shows the selected profile while the operation palette displays its settings.
For an extrusion, enter a positive depth.
For a revolution, choose an axis in the sketch plane, its signed offset along the other sketch axis, and an angle greater than 0° and at most 360°.
A profile can meet the axis at its boundary and must stay on one side of the axis.
Revolution supports rectangles, circles, polygons, and contours made of lines and circular arcs, including closed regions with cutouts.
If the axis crosses the profile, Studio shows the profile face-on with a dashed axis and keeps **Create Solid** disabled until the geometry is valid.

**Create Solid** validates the geometry and adds the Solid and its linked operation as one Undo action.
The new Solid uses the Component frame, so the profile stays at its authored plane and location.
Open **Edit Extrusion…** or **Edit Revolution…** in Solid Geometry to change the sweep parameters.
Use **Edit Sketch** separately to change the linked plane or profile.
Edits that change geometry mark manually entered mass properties for review.

## Add a Boolean sketch feature

Select an existing CAD Solid, open **Solid → Boolean**, and choose the extrusion or revolution variant.
Choose a saved Sketch profile and select **Add material**, **Cut material**, or **Intersect**.
Enter the sweep dimensions and choose **Apply**.
Studio binds the profile through the Solid's current pose relative to the Component.
The CAD worker checks that the operation changes the material and leaves one closed Solid before applying it as one Undo action.

## Edit the CAD history

Open **Edit CAD Parameters…** in the Solid's Geometry properties to add a named length or change its expression.
For an existing parameter, Studio shows the current evaluated value in the Project's length units.
Component CAD parameters are available to the Component's Sketches and Solids.
A Solid-local parameter is available only to operations in that Solid.
An expression can use earlier visible parameters.
Apply rebuilds the dependent features and commits the expression as one Undo action when the rebuilt geometry is valid.
If the Solid uses a package-owned STEP base, Studio admits the edit against the same base file revision used by the CAD worker.

Select a step in the **CAD Timeline** or open **Edit CAD Features…** in the Solid's Geometry properties to browse operations in build order.
Select **Edit Sketch** on an extrusion or revolution to open its Component Sketch.
Use **Edit Sweep…** to change the operation's settings without changing the Sketch.
Use **Suppress Feature** or **Restore Feature** on an operation after the base.
Select a feature to edit its length expressions and review the evaluated lengths.
Editable lengths include hole diameter, blind-hole depth, chamfer distance, fillet radius, shell thickness, Boolean extrusion depth, and both linear pattern spacings.
**Apply Dimensions** rebuilds all edited dimensions in one Undo action.
Suppressed features retain their IDs, expressions, and place in the authored history.
Studio rebuilds the enabled feature history before applying each change as one Undo action.
If an active mirror or pattern uses the selected feature, suppress the dependent operation first.
Restore the source feature before restoring its mirror or pattern.
Select **Remove Feature** to delete the operation and rebuild the history as one Undo action.
Remove any mirror or pattern that references the operation first, including suppressed repeats.
The operation's sketch remains available to any other feature that uses it.

Open **Add Hole…** in the Geometry properties of an existing CAD Solid to create a through or blind hole.
Choose a signed Solid-local side and enter the center on its two remaining axes.
Use a length expression for diameter or blind depth.
The CAD worker validates available stock and applies the new feature in one Undo action.

Open **Add Fillet…** or **Add Chamfer…** in the Geometry properties to treat one or more straight CAD base edges.
Right-click near a visible edge and choose **Fillet This Edge…** or **Chamfer This Edge…** to start with that edge selected.
Studio resolves the selection against the exact CAD history and records a coordinate inside the selected base segment.
For each edge, choose its two signed base planes and use **Add Edge**.
If earlier operations split the edge, specify a coordinate inside the intended segment along the remaining local axis.
Enter the shared radius or distance as a length expression.
Studio rebuilds the entire feature history and applies the selected edges together as one Undo action.

Open **Add Shell…** in the Geometry properties to hollow an existing CAD Solid inward.
Select one or more signed local faces of the CAD base as openings and enter a wall thickness or length expression.
The CAD worker follows each face through feature history and checks that the offset leaves one closed Solid.
Studio applies the shell as one Undo action.

Open **Repeat Feature…** in the Geometry properties to mirror or pattern an enabled hole or Boolean sketch operation.
**Mirror** uses a signed offset along the positive local axis perpendicular to the selected plane.
**Linear Pattern** uses a signed spacing along the selected axis.
Enable **Second direction** to repeat the same feature along two different axes in one Grid pattern.
Both counts include the original along their respective axes and multiply to at most 64 positions.
**Circular Pattern** uses an axis through a local center and a signed angle greater than zero in magnitude and at most 360°.
The count includes the original, and a full turn spaces the copies without duplicating it.
Studio applies the entire repetition as one Undo action after checking every copy.

## Author linked Sketches and sweeps in XML

Place `<cad_parameter>` and `<sketch>` records directly on the integrated Component.
Each Component CAD parameter is a length and can reference earlier Component parameters.
Use metres by default, or specify `mm`, `cm`, or `m` explicitly.
Each `<cad>` contains the Solid's base and ordered features.
A sweep names one Component Sketch and one profile within it through `sketch` and `profile`.
A Solid can declare additional local `<parameter>` lengths inside `<cad>` for its own operations.
A Sketch's `<equal_diameters first="plate" first_cutout="1" second="plate" second_cutout="2"/>` links two circular cutouts of the same profile.
Each side names a profile and an optional one-based cutout position.
Omit the cutout position to refer to a circular exterior.
Give the two circles equal literal diameters or the same length expression.
A Sketch's `<line_constraint kind="parallel" reference="edge" reference_edge="1" driven="guide" driven_edge="1"/>` adjusts the driven segment from the reference segment.
Segment positions are one-based within the named Sketch entity.
Use `perpendicular` for a right angle or `equal` for equal length.
The optional `reversed="true"` selects the opposite orientation of an angular relationship.
The driven endpoint must have independent literal coordinates, and relationships cannot write the same endpoint or depend on one another in a cycle.

```xml
<component schema="1" uid="uid://2bvtoaklbfeoxh2jjscvw5vh5u" name="Drilled plate">
  <cad_parameter name="width" value="60 mm"/>
  <cad_parameter name="thickness" value="12 mm"/>
  <cad_parameter name="mount" value="width / 2 - 18 mm"/>
  <sketch id="outline" label="Outline" plane="xy">
    <profile id="main"><rectangle width="width" height="30 mm"/></profile>
  </sketch>
  <sketch id="fastener" label="Fastener" plane="xy" offset="-1 mm">
    <profile id="bore"><circle x="mount" diameter="6 mm"/></profile>
  </sketch>
  <solid id="plate" geometry="cad">
    <cad>
      <extrude id="stock" sketch="outline" profile="main" depth="thickness"/>
      <extrude id="bore" sketch="fastener" profile="bore" depth="thickness + 2 mm" mode="cut"/>
    </cad>
  </solid>
  <primary body="plate"/>
</component>
```

A Sketch can contain zero to 32 uniquely named profiles.
Each profile has one closed exterior rectangle, circle, polygon, or contour.
Rectangles and circles use a center of `x="0" y="0"` by default.
A polygon uses 3 to 64 ordered `<point x="…" y="…"/>` elements, with automatic closure.
A contour uses 2 to 64 ordered `line` and `arc` segments.
The `x` and `y` values mark the start of a segment, and the next segment starts at its end.
The last segment ends at the first start point.
An arc also specifies `through_x` and `through_y` on the circle between those endpoints.
A contour with two segments needs an arc.

```xml
<sketch id="rounded_end" label="Rounded end" plane="xy">
  <profile id="main">
    <contour>
      <arc x="-10 mm" y="0" through_x="0" through_y="10 mm"/>
      <line x="10 mm" y="0"/>
    </contour>
  </profile>
</sketch>
```

A line can declare `axis="horizontal"` to share its start and end Y coordinate, or `axis="vertical"` to share X.
Each group of connected coordinates has one authored length or expression.
Omit the other attributes for that coordinate in the group.
The following profile uses the Component's `width` parameter and a 20 mm height.

```xml
<sketch id="linked_rectangle" label="Linked rectangle" plane="xy">
  <profile id="main">
    <contour>
      <line x="0" y="0" axis="horizontal"/>
      <line x="width" axis="vertical"/>
      <line y="20 mm" axis="horizontal"/>
      <line axis="vertical"/>
    </contour>
  </profile>
</sketch>
```

For an extrusion, place up to eight `<cutout>` elements after the exterior in the same profile.
Each contains one rectangle, circle, polygon, or contour and shares the Sketch plane and parameters.
Cutouts must sit entirely inside the exterior and be separate from one another.

```xml
<sketch id="drilled_plate" label="Drilled plate" plane="xy">
  <profile id="main">
    <rectangle width="width" height="30 mm"/>
    <cutout><circle x="mount" diameter="6 mm"/></cutout>
  </profile>
</sketch>
```

The `xy`, `xz`, and `yz` planes extrude along +Z, −Y, and +X respectively in the Component frame.
The two profile coordinates follow the plane's named axes, and `offset` moves the whole Sketch along its normal.
For a custom plane, set `plane="custom"` with a Component-local `origin` in metres and a unit quaternion `rotation` in `x y z w` order.
The rotation maps the Sketch's local axes and normal into the Component frame.

```xml
<sketch id="tilted" label="Tilted plate" plane="custom" origin="0.02 0 0.015"
        rotation="0 0.3826834323650898 0 0.9238795325112867">
  <profile id="main"><rectangle width="20 mm" height="15 mm"/></profile>
</sketch>
```

A sweep can create the base or follow an existing base using `mode="add"`, `mode="cut"`, or `mode="intersect"`.
Every operation must change the material and retain one closed Solid.
An optional pair of `binding_position` and `binding_rotation` attributes maps Component-local coordinates into the Solid frame captured when the feature was added.
Without that pair the binding is the identity.
Several sweeps can reference the same profile, including sweeps on different Solids in the owning Component.
Changing a Sketch or Component parameter rebuilds its affected Solid histories.

For a revolution, select one of the two named axes of the principal plane or the Sketch's local `x` or `y` for a custom plane.
The axis follows the Sketch plane offset, and `axis_offset` moves it along the other axis in that plane.
The axis offset defaults to zero and can use visible length parameters.
Angles default to a full turn and must be greater than zero and at most 360 degrees.
Use `deg` or `rad` in angle expressions, or enter an angle in degrees without a unit.
Partial angles turn according to the right-hand rule around the positive axis.
The profile must stay on one side of the axis, and an edge may meet the axis if the result is a valid closed Solid.

```xml
<cad_parameter name="axis_x" value="2 mm"/>
<sketch id="wall" label="Hub wall" plane="xz">
  <profile id="section">
    <rectangle x="axis_x + 10 mm" y="6 mm" width="4 mm" height="12 mm"/>
  </profile>
</sketch>
<solid id="hub" geometry="cad">
  <cad>
    <revolve id="stock" sketch="wall" profile="section" axis="z" axis_offset="axis_x"/>
  </cad>
</solid>
```

## Chamfer or fillet base edges

Add a `chamfer` for a flat bevel or a `fillet` for a constant-radius round.
Each feature takes a shared dimension and 1 to 64 `edge` selections.

```xml
<cad>
  <box id="stock" size="0.06 0.03 0.012"/>
  <hole id="bore" center="0 0" diameter="0.006" depth="through"/>
  <chamfer id="bevel" feature="stock" distance="2 mm">
    <edge planes="+Z +Y"/>
    <edge planes="+Z -Y"/>
  </chamfer>
  <fillet id="round" feature="stock" radius="1.5 mm">
    <edge planes="-Z -Y"/>
  </fillet>
</cad>
```

`feature` names the base in this Solid.
Each `edge` has `planes` to select a straight edge on the two named sides of the base's local bounds.
The example bevels both upper edges parallel to X by 2 mm and rounds the lower negative-Y edge with a 1.5 mm radius.
The distance and radius accept length expressions using the Solid's parameters.
Each reference follows its base edge through resizing and preceding features.
If the edge has split, the diagnostic lists the candidate spans and the remaining axis.
Set `at` on that `edge`, in metres, inside the intended segment on that axis to choose it explicitly.
For example, `at="-0.02"` selects the segment that contains −20 mm.
Repair the named feature and selection before preparing a fresh Run or export if any edge disappears, is ambiguous, or resolves to the same edge as another selection.

## Hollow an enclosure

Add a `shell` feature with a wall thickness and at least one opening.

```xml
<cad>
  <parameter name="wall" value="2 mm"/>
  <box id="stock" size="0.06 0.04 0.024"/>
  <shell id="tray" feature="stock" open="+Z" thickness="wall"/>
</cad>
```

The example keeps the outer dimensions at 60 × 40 × 24 mm, with 2 mm walls and a 2 mm floor.
Each signed side in `open` selects one surviving planar outer face of the base.
Use `open="+Z -Z"` for a sleeve with openings on both ends.
The wall thickness accepts a length expression, including a Solid-local parameter.
The enclosed material must still form one valid solid after the inward offset.
If the opening is missing, matches more than one face, or the thickness is unbuildable, Studio identifies the shell feature in the rebuild error.
For STEP, STL, and 3MF, the exported geometry includes the cavity.
The current convex simulation collider fills the cavity.

## Mirror or pattern a feature

Use an earlier hole or Boolean sketch operation in the same Solid as the source.
For example, drill a 4 mm hole at local X = 18 mm and mirror it across a YZ plane at X = 2 mm.

```xml
<cad>
  <box id="stock" size="0.08 0.06 0.01"/>
  <hole id="mount" center="0.018 0.01" diameter="0.004" depth="through"/>
  <mirror id="left_mount" feature="mount" plane="yz" offset="2 mm"/>
</cad>
```

The mirror planes `xy`, `xz`, and `yz` use offsets in the positive Z, Y, and X directions respectively.
The offset defaults to zero and accepts a length expression.
The example places the mirrored hole at X = −14 mm.

To make a row from the same starting hole, use `<linear_pattern id="row" feature="mount" axis="y" count="4" spacing="-12 mm"/>`.
To extend that row into a grid, add `second_axis="x" second_count="3" second_spacing="20 mm"` to the same feature.
Provide all three second-direction attributes together, with a different axis and signed spacing of at least 0.001 mm in magnitude.
Spacing is a signed length expression along the named Solid-local axis.

To repeat the starting hole four times around a Z axis through local (4, −2, 0) mm, use `<circular_pattern id="ring" feature="mount" axis="z" count="4" center="0.004 -0.002 0"/>`.
The center is in metres and defaults to the Solid origin.
The default angle is one turn, with equal spacing around the circle.
For a partial arc, the final copy lands at the specified angle from the source.
Positive angles follow the right-hand rule and negative angles reverse the order.
Both patterns accept counts of 2 to 64, including the source.
Every copy must fit the stock and leave one valid solid.

## Query exact geometry from a local ray

Use `cad pick` with a Solid ID or a nested occurrence path.

```sh
phoxal-studio cad pick component.xml --solid plate --kind bore \
  --origin 0.014 0.008 0.05 --direction 0 0 -1
```

The ray origin, range, tolerance, and reported points use metres in the Solid's local frame.
STEP import scale and axes apply before the query.
Face queries return the first surface, intersection point, and outward normal when it can be evaluated.
Edge queries return the nearest edge on the first visible face within the snap tolerance, with the ray distance measured to that face.
Bore queries return the center, radius, and outward normal of a visible circular opening into an inward cylindrical wall.
This includes bores with a flat floor and through bores with no face directly behind the ray.
Use `--kind stock-face` on a Solid with an authored CAD Box base to identify one uniquely retained stock face at the nearest exact hit.
The result includes the base feature ID, signed side, and Solid-local hit point and distance.
An unsuccessful stock-face query reports `no_hit`, `ambiguous_nearest_face`, `not_planar_interior`, `ambiguous_stock_face`, or `untracked_face`.
An intervening generated surface blocks selection of stock behind it.
A miss returns `"hit": null`.
The report describes the evaluated geometry at the given ray, without an Open Cascade topology index.

Use `cad resolve-stock-face component.xml --solid plate --base stock --side +Z --anchor 0.01 -0.005` to reevaluate a retained face and anchor.
The two anchor coordinates use metres in the ascending order of the remaining axes.
An X face uses Y and Z, a Y face uses X and Z, and a Z face uses X and Y.
The worker requires one surviving face for the authored base and signed side and checks that the anchor lies strictly inside its trim.
The command returns `point_m` or a reason such as `missing_face`, `split_face`, `outside_trim`, `boundary`, or `wrong_base`.
Another surface in front of a retained face does not change an existing reference.

## STEP export

Use `phoxal-studio cad export system.xml --output assembly.step` to export the saved Component or System with named Solid components at their authored placements and initial Joint positions.
Use `--solid child/plate` to export one Solid in its local frame for external editing.
The exported geometry includes any authored CAD features and applies the Solid's import axes and scale.
Boxes, spheres, cylinders, capsules, imported STEP, and evaluated CAD Solids can be exported together.
A mesh-only GLB requires an exact STEP source for this command.
An assembly may be exported before its mechanical attachments are authored.
Choose a new `.step` or `.stp` filename.
The same [STEP worker](../crates/geometry/native/README.md) prepares the geometry and writes the file.

## Replace a Solid with a revised STEP

Export the individual Solid in its local frame and keep that origin and orientation when editing in external CAD.
In Solid properties, choose **Replace geometry…**, select the revised STEP, and review the size and bounds in the Solid's local frame before selecting **Replace**.
Studio reads the embedded STEP units with +X forward and +Z up.
The STEP must contain one closed solid with a uniform physical material assignment.
The accepted STEP becomes the Solid's new base feature, and additional Phoxal features can build on that base.
Undo and Redo restore the previous and revised geometry in Studio.

To review a saved Solid from the command line, pass the XML file of its owning integrated Component and the Solid's local ID.
Repeat the command with the returned review token to accept the exact source and STEP revisions.
Keep the owning Studio document closed while writing a saved replacement.

```sh
phoxal-studio cad replace component.xml --solid adapter --with revised.step
phoxal-studio cad replace component.xml --solid adapter --with revised.step --accept <review-token>
```

The Solid retains its ID, pose, physical material, and connections.
The prior CAD features are replaced by the new base.
Studio recalculates automatic mass, center, and inertia and rebuilds convex collision from the new geometry.
Manual mass values stay in place and trigger a setup warning until you confirm them in the Solid's **Physics** tab or choose calculated mass.
Check **Attachment fit** in the containing System for geometry changes, contact, and interference.

## Manufacturing export

Select one Solid and use the desired filename extension.

```sh
phoxal-studio cad export system.xml --solid drivetrain/adapter --output adapter.3mf
phoxal-studio cad export system.xml --solid drivetrain/adapter --output adapter.stl
```

The command accepts an exact primitive, evaluated CAD geometry, or a STEP import containing one closed solid.
It applies the Solid's import axes and scale, keeps the resulting local orientation, and translates the lower bounds to the print origin.
Both formats use millimetres and the same tessellation.
For binary STL, choose millimetres when the slicer asks for units.
The command checks that the tessellation encloses a consistently oriented volume and writes a new output file only after it passes.
Open the file in a slicer to set the print orientation and device-specific options.
3MF packages follow the [3MF Core Specification](https://github.com/3MFConsortium/spec_core/blob/master/3MF%20Core%20Specification.md).

## Open in CAD

**Open in CAD** hands off the original file of a directly imported GLB or STEP Solid.

In Blender, choose **Copy Path & Launch**, then import via **File → Import → glTF 2.0**.
Paste the full path into the location bar at the top of Blender's file browser, press Enter, then choose **Import glTF 2.0**.
Use **Open File** with a FreeCAD build that supports GLB import or with another tool that opens GLB directly.
Choose a STEP-capable CAD application for STEP sources.
