# STEP import worker

Studio accepts a STEP source through `phoxal-step-import`, a separate Open Cascade process.
Run these commands from the repository root with an Open Cascade SDK available in `OCCT_ROOT`.
The prefix must provide `include/opencascade` and `lib`, with the Open Cascade libraries and their dependencies available to the system loader.

```sh
step_tools=$(mktemp -d)
c++ -std=c++17 -O2 -Wall -Wextra -Werror \
  -isystem "$OCCT_ROOT/include/opencascade" -L "$OCCT_ROOT/lib" \
  -Wl,-rpath,"$OCCT_ROOT/lib" studio/crates/geometry/native/step_import.cc \
  -o "$step_tools/phoxal-step-import" \
  -lTKDESTEP -lTKDEGLTF -lTKRWMesh -lTKMesh -lTKXSBase -lTKXCAF -lTKLCAF \
  -lTKCDF -lTKBO -lTKTopAlgo -lTKBRep -lTKGeomAlgo -lTKGeomBase -lTKG3d -lTKMath -lTKernel -lTKPrim -lTKFillet -lTKOffset

PHOXAL_STEP_IMPORTER="$step_tools/phoxal-step-import" studio/target/debug/phoxal-studio
```

The worker can also be installed beside the Studio binary.
The [Studio macOS app bundle](../../../docs/DISTRIBUTION.md) includes the worker and the libraries it needs.
The SDK and the base Studio binary build without Open Cascade.
The worker build is verified with Open Cascade 7.9.3 on Apple Silicon macOS and 7.9.2 on Ubuntu 26.04 ARM64.
On Ubuntu, install the C++ compiler and Ubuntu's developer package and set `OCCT_ROOT=/usr`. [Ubuntu Open Cascade developer package](https://packages.ubuntu.com/resolute/libocct-data-exchange-dev)
Native packaging and the full Linux desktop application require separate verification.

Studio starts each worker in a private staging directory and reaps it when the operation is cancelled, exceeds its deadline, or exceeds the measured memory budget.
On macOS, Studio checks the current and lifetime peak physical memory footprint at 20 ms intervals and terminates an observed worker above 512 MiB.
A memory spike can exceed the threshold between samples.
On Linux, the launcher applies a 512 MiB address-space limit before executing the worker.
On Unix, each worker output file is limited to 32 MiB and core dumps are disabled.
Failed operations discard their scratch outputs before they can update the package or prepare a Run.
Run `cargo test --locked --manifest-path studio/Cargo.toml -p phoxal-geometry --lib step_worker::tests` to check the worker supervisor without building the desktop application.
The process budgets use [macOS process accounting](https://github.com/apple-oss-distributions/xnu/blob/main/libsyscall/wrappers/libproc/libproc.h) and [Linux resource limits](https://www.kernel.org/pub/linux/docs/man-pages/book/man-pages-6.13.pdf).

Studio invokes `--prepare INPUT MESH MASS` with one frozen STEP input and explicit mesh and mass output paths in a temporary directory.
Preparation and evaluation also write `MESH.edges`, a private `cad-edges-v1` report of bounded B-rep display segments in metres.
The report includes the sampled curves of model edges and omits degenerate edges and periodic face seams.
Studio transforms the segments with the same import orientation and scale as the shaded mesh.
Rebuild the Studio binary and STEP worker together when updating the report format.
The interactive import starts with `--prepare-import INPUT MESH MASS TOPOLOGY`.
The additional output contains `single` for one closed solid or `assembly` for several closed solids.
Studio evaluates a single solid as an editable CAD base and places an assembly as one rigid Solid using the worker's mesh.
An unsupported topology produces a worker error before Studio writes any package files.
Source data stays in the authored STEP, and mesh output is admitted using the existing binary glTF validation and geometry budgets.
The worker uses embedded STEP units, validated BRep geometry, and tessellation settings of 0.025 mm linear deflection and 0.25 radians angular deflection.
For one closed solid it also returns uniform-density geometric volume in mm³, the centroid in mm, and the centroidal inertia tensor in mm⁵.
The worker integrates volume, centroid and inertia together with adaptive Gauss-Kronrod quadrature.
The versioned report identifies shapes whose volume or material distribution cannot be qualified by this path.
Studio validates and transforms the properties into its canonical frame before applying the authored material density.
For authored CAD, Studio invokes `--evaluate INPUT MESH MASS STEP [BASE]` with a bounded feature request in millimetres.
The first operation builds a centred box, sketch extrusion, or sketch revolution, or opens a private copy of a single closed STEP solid supplied as `BASE`.
The worker checks local stock continuity and bore clearance before cutting STEP stock.
The `cad-v9` request carries ordered through and blind holes, sweeps, edge treatments, shells, mirrors, and patterns.
Extrusion depth is signed in millimetres, with negative values extending opposite the Sketch normal.
If the worker can attribute a rejected evaluation to its base or a feature, it writes `MASS.failure` with one `cad-failure-v1 FEATURE_ID` line and retains the diagnostic on stderr.
Studio validates the ID against the submitted CAD recipe before marking a feature.
A two-direction linear pattern sends `grid_pattern ID SOURCE AXIS COUNT SPACING SECOND_AXIS SECOND_COUNT SECOND_SPACING`.
Counts multiply to at most 64 placements including the original, with the first axis changing fastest.
Rust resolves local sketch expressions and translates rectangle, circle, polygon, and contour profiles into bounded millimetre requests.
A contour starts with `contour <count>` followed by ordered `line <x> <y>` or `arc <x> <y> <through_x> <through_y>` segments.
Each segment starts at `(x, y)` and ends at the next segment's start, including the closing segment.
The worker uses exact line and circular-arc edges for extrusion and revolution.
Either operation can send `region <count>` followed by one exterior profile and one to eight cutout profiles on the same plane.
The worker checks that every cutout lies strictly inside the exterior and that cutouts are disjoint, then builds one planar face with the inner boundaries.
A sketch request uses a principal plane or an explicit Solid-local origin with orthonormal normal and X directions.
The signed offset moves the frame along its normal in either form.
The worker builds exact prisms and revolutions for union, subtraction, and intersection.
Each Boolean operation must change the material and leave one closed solid. [OCCT intersection API](https://occt3d.com/dev/doc/refman/html/class_b_rep_algo_a_p_i___common.html)
For a newly appended Boolean sweep or edge treatment, Studio invokes `--evaluate-preview INPUT MESH MASS STEP CUE [BASE]` with an additional private output path.
The Boolean cue is a GLB of the exact result minus the previous stock for Join, or the previous stock minus the result for Cut and Intersect.
The edge treatment cue reports the selected straight stock segments in metres before the operation changes them.
The cue exists only during feature review, and the same result STEP, mesh and mass are admitted when the edit is applied.
A revolution request specifies the positive axis as a profile coordinate index, its perpendicular offset in millimetres, and a sweep angle in radians. [OCCT revolution API](https://occt3d.com/dev/doc/refman/html/class_b_rep_prim_a_p_i___make_revol.html)
The geometric bounds of the exterior in Sketch coordinates detect an axis crossing even when an arc's endpoints and through point all lie on the same side.
Chamfers and fillets identify their base feature, resolved distance or radius in millimetres, and one or more edges.
Each edge identifies two signed local planes and an optional position along the remaining axis.
The worker tracks surviving and modified base edges through each operation and reports the missing, ambiguous, or duplicate selection.
The result must be one valid closed solid, and the treated contours must match the selected edges. [OCCT chamfer API](https://occt3d.com/dev/doc/refman/html/class_b_rep_fillet_a_p_i___make_chamfer.html), [OCCT fillet API](https://occt3d.com/dev/doc/refman/html/class_b_rep_fillet_a_p_i___make_fillet.html)
A shell identifies its base, wall thickness in millimetres, and one or more signed opening sides.
The worker tracks the outward planar base faces through prior feature history and requires one surviving face per selected side.
It offsets inward and checks that the result removes material and retains a valid closed solid. [OCCT thick-solid API](https://occt3d.com/dev/doc/refman/html/class_b_rep_offset_a_p_i___make_thick_solid.html)
A hole request carries the signed drilling side, center on the other two axes, diameter, and a blind depth in millimetres or the `through` token.
The worker resolves a blind hole's planar entry face through feature history and checks stock continuity beyond the tool tip.
Mirror and pattern requests reference an earlier hole or Boolean sketch operation.
Rebuild errors identify the first failing position, counting the original as position 1.
The worker transforms the hole axis or exact tool shape and rechecks every copy against the result of the previous operation. [OCCT transformation API](https://occt3d.com/dev/doc/refman/html/classgp___trsf.html)
The worker emits one stable B-rep STEP artifact, its display mesh, and the same mass report used for imported parts.
Studio owns the feature source and uses the evaluated STEP for exact inspection.
For STEP export, Studio invokes `--export-assembly MANIFEST STEP` with frozen geometry and part transforms in a private directory.
The worker creates named XCAF part definitions and placed components for an assembly, or a single named STEP part for a local Solid export.
Studio admits the resulting file within the STEP size limit and writes it to a new destination.
For exact geometry inspection, `--pick MANIFEST RAY REPORT` uses one staged Solid in its local frame, including any import scale and orientation.
The `step-pick-v1` ray supplies a requested geometry kind, origin, direction, maximum ray length, and snap tolerance.
The worker intersects the B-rep and reports a face witness, an exact nearby edge point, or the geometry of a visible circular bore opening. [Open Cascade face intersector](https://occt3d.com/dev/doc/refman/html/class_int_curves_face___shape_intersector.html)
Sketch placement uses the `plane` mode to require a unique nearest hit in the interior of a planar face.
It also returns the face's bounded boundary curves, including visible cutout rims, for viewport preselection.
`--pick-stock-edge MODEL RAY REPORT [BASE]` evaluates an authored CAD Solid and looks for an exact nearby edge in the same local frame.
Its version 2 report returns the signed base planes, the clicked interior coordinate, and the two exact endpoints of the surviving straight segment in ascending order along the unselected axis.
Studio uses the endpoints for highlighting and selection and saves the plane pair and interior coordinate in the feature.
The result is empty for generated edges, segment endpoints, or tied picks.
`--pick-stock-face MODEL RAY REPORT [BASE]` evaluates an authored CAD Solid and selects the nearest visible planar face that resolves to one surviving outward base side.
The optional `BASE` supplies a staged STEP source for a STEP-backed CAD Solid.
The report includes the signed base side and a bounded face outline for display when available.
Shell saves the signed side, and the box-only stock-face query for mount anchors retains its separate eligibility rule.
For manufacturing, `--export-mesh MANIFEST MESH` uses the same local Solid request and requires one closed B-rep solid.
The worker tessellates after applying the import scale and axes, and Studio verifies and encodes the resulting mesh as STL or 3MF in millimetres.
The [OCCT exchange guide](https://github.com/Open-Cascade-SAS/OCCT/wiki/de_wrapper) describes the STEP and glTF interfaces used here.

The same worker inspects bore walls, fastener geometry, separation and interference at the staged assembly poses.
The viewport fit overlay and the Clearance measurement share `--separation MANIFEST REPORT` for CAD surface witnesses and common volume.
The assembly manifest holds two captured parts and their poses and supports the same STEP and primitive geometry as export.
The worker accepts closed B-rep solids and imported compounds of closed solids, and reports closest points, separation and common volume in its millimetre frame.
Rebuild the worker with Studio when the private inspection format changes.
Fit qualification and fixture build commands are in [STEP fastener qualification](../../../qualification/step-fastener/README.md).
