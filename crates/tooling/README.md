# Studio native tooling

This library owns the XML source model, inert resolver, resource and interface checks, and Rust binding generation.
Studio and the CLI use it to prepare cached Rust bindings for Drivers and Scenarios.
Its dependencies stay at the source, package and binding layer.
The [project crate](../project/Cargo.toml) uses the source tools to implement document sessions and mutable authoring history.

```sh
cargo test --offline --locked --manifest-path studio/Cargo.toml --package phoxal-tooling
cargo test --offline --locked --manifest-path studio/Cargo.toml --test boundaries -- --ignored
```
