# Static GLB geometry

In a System, **Add → Import GLB** inspects a binary glTF file on a cancellable worker.
Review its metres-per-unit, source-up, and source-forward settings in the Solid editor.
Node transforms and unit conversion are baked once into canonical X-forward, Y-left, Z-up geometry.
The decoder preserves supported static PBR materials, textures, normals and tangents.
Unsupported animation, skinning, external resources or malformed geometry fail inspection.

Import copies the original GLB into the owning package's `assets/` directory and starts placement of one local Solid.
Confirm placement to add the Solid to the draft, then Save to write the System definition.
Review the collision and mass model before running.
Dynamic Solids can use a convex approximation or qualified compound parts.
Use derived mass only for supported source volumes and authored mass properties when the selected collider requires them.
Fixed triangle meshes require manual mass properties and a single-Solid System with fixed world placement.

Asset paths resolve beside the owning definition and must remain within its package.
A captured Run retains its decoded assets.
Reset uses those assets, while fresh preparation reads and validates the current files.

Individual sources are bounded to 32 MiB.
A prepared closure is bounded to 256 MiB of retained decoded data.
The decoder has independent node, triangle, image and workspace bounds.

Visible-surface picking evaluates material, interpolated vertex and base-color texture alpha and skips culled back faces.
Transparent triangles do not hide another visible triangle or Solid behind them from selection.
Opaque materials ignore alpha; masked materials apply their cutoff and blended surfaces remain selectable wherever their alpha is positive.
These rules follow the [glTF material specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#_alpha_coverage).
CPU picking samples the base texture level with the declared magnification filter, wrap modes and UV set, including the renderer's RGBA16-to-RGBA8 conversion.
It does not reproduce raster edge coverage, derivatives or minification footprints, so a screen pixel exactly at a filtered edge can differ from the point query.
