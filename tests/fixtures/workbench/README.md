# Workbench source fixtures

These schema 1 sources exercise independently openable System, Scene and Scenario roots.
They belong to Studio's native source and execution tooling.
The [current end-user journeys](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/README.md) cover passive physics, powered control and independent Scenarios.

Run the Cargo proof from the repository root:

```sh
cargo run --offline --manifest-path studio/Cargo.toml -- check studio/tests/fixtures/workbench/rover/components/drive/component.xml
```

The Drive uses the `physical` module supplied by `#[phoxal::driver]` through the prepared Cargo project.
Its Cargo manifest declares the portable SDK by version.
The Drive's Rust qualification applies an ordinary target to one instance and checks independent targets, Encoder samples and actuation requests.
The Encoder-removal test copies unchanged Driver code, removes the Component Encoder, regenerates its bindings and requires rustc E0609 for `joint_axle_encoder`.

| Sources | Supported purpose |
| --- | --- |
| `primitive/component.xml` | Single passive Solid, inert resolution and physics |
| `mechanisms/{fixed,linear}/component.xml`, `rover/components/drive/component.xml` | Local Fixed/Linear/Rotational mechanisms and compiled physical bindings |
| `wheel`, `drive-wrapper` | Body-free wrapper, explicit primary forwarding and named Output attachment |
| `rover/components/electronics/**`, `rover/system.xml` | Nested Battery/Computing resources and independent Drive occurrences |
| `free-scene/scene.xml`, `button/component.xml` | Free placement and local physical plunger |
| `imported/component.xml`, `imported/assets/cube.glb` | Watertight cube for imported collider and mass checks |
| `invalid/*.xml` | Unsupported Project root, missing Solid dimensions and Scene Driver rejection |

The passive Scene executes without Cargo or Scenarios:

```sh
cargo run --offline --manifest-path studio/Cargo.toml -- run studio/tests/fixtures/workbench/passive-scene --steps 1500
```

Automated fixtures do not qualify native interaction, components, final visual design or accessibility.
