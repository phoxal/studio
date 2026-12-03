# STEP fastener qualification

This qualification generates independent STEP test parts and passes them through the same Open Cascade worker and fit rules as Studio.
The fixtures and native binaries are kept outside the repository.
The same fixtures exercise automatic mass and inertia on closed STEP parts in millimetres and inches with a nondefault import scale and orientation.
The open face and multi-solid specimens require explicit mass properties, which the normal mass path preserves.

## Evidence required

The worker classifies cylindrical faces by their solid-side normal and checks that each trimmed face covers its reported angular and axial interval.
The geometry crate combines complementary seams on the same solid and requires a full cylindrical wall.
A counted screw has a head at the end of a coaxial shank, engages compatible bores in both parts, and seats its head at the entrance of the first bore.
The worker checks part separation and common volume in the exact imported solids at their authored transforms.
It checks seating and interference on the actual solid members when the screws and a mounted body share a STEP asset.
The worker measures nearby member pairs after excluding distant members with conservative bounds.
The fit test uses a 0.015 mm coaxial tolerance, a 0.02 mm seating tolerance, up to 0.25 mm of radial clearance capped at 20% of the shaft radius, and 0.001 mm³ of allowable numerical interference.
Studio requires two distinct seated locations for a unique body pair and hands competing pairs to the body chooser.
The integrated path recognizes conventional cylindrical shanks and heads that have their own closed solid, including inside a multi-solid STEP asset.
Helical threads, different fastener forms, and features fused into an imported body need further qualification.

## Reproduce

Build the [production STEP worker](../../crates/geometry/native/README.md) first.
Run from the repository root with the same `OCCT_ROOT` and `step_tools` values.

```sh
c++ -std=c++17 -O2 -Wall -Wextra -Werror \
  -isystem "$OCCT_ROOT/include/opencascade" -L "$OCCT_ROOT/lib" \
  -Wl,-rpath,"$OCCT_ROOT/lib" studio/qualification/step-fastener/fixtures.cc \
  -o "$step_tools/step-fixtures" \
  -lTKDESTEP -lTKXSBase -lTKBO -lTKPrim -lTKTopAlgo -lTKBRep -lTKG3d -lTKMath -lTKernel

export PHOXAL_STEP_IMPORTER="$step_tools/phoxal-step-import"
export PHOXAL_STEP_FIXTURES="$step_tools/step-fixtures"
cargo test --locked --manifest-path studio/Cargo.toml -p phoxal-geometry --test step_fastener -- --ignored --nocapture
cargo test --locked --manifest-path studio/Cargo.toml --bin phoxal-studio step_placement_commits -- --ignored
cargo test --locked --manifest-path studio/Cargo.toml -p phoxal-studio --test cli cad_chamfer -- --ignored
```

## Verified geometry cases

The product worker passed these geometry cases under the production supervisor on Apple Silicon macOS with Open Cascade 7.9.3 and Ubuntu 26.04 ARM64 in a VM with Open Cascade 7.9.2.

| STEP input | Valid screw locations | Parent evidence |
| --- | ---: | --- |
| Assembled camera and bracket | 2 | Unique |
| Both screws modeled inside the camera STEP or the bracket STEP | 2 | Unique |
| One raised screw or two duplicate screws inside the camera STEP | 1 | Insufficient |
| Embedded screws spanning a gap between mounted bodies | 0 | Insufficient |
| Same assembly with an inch-authored bracket | 2 | Unique |
| Same assembly rotated and translated | 2 | Unique |
| Single fastener or repeated screw location | 1 | Insufficient |
| Camera-to-bracket gap or undersized holes | 0 | Insufficient |
| Raised head, unseated shank, loose fit, off-axis shank, or headless boss | 1 | Insufficient |
| Two competing brackets | 2 per bracket | Ambiguous |
| RealSense D435 central bore with a matching bracket and fastener | 1 | Insufficient |

The repository RealSense STEP imported as 13 closed solids with 85 faces and five complete cylindrical bores.
Its central bore accepted a separately authored bracket and screw at the expected seating position.
The verified RealSense asset SHA-256 is `90b4224f9b952c4c39838413941800021ccbfe390b95488c4d4708c697a6f4cd`.

See the [OCCT STEP guide](https://github.com/Open-Cascade-SAS/OCCT/blob/V7_9_3/dox/user_guides/step/step.md) for shape translation and units.
