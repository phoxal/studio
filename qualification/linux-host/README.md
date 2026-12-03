# Linux Host VM qualification

This bench captures the macOS-to-Ubuntu transport experiments used to choose the initial Host architecture.
The measurements were taken on an Apple M5 Pro Mac with macOS 26.6.2, Lima 2.1.0 and Ubuntu 24.04.4 ARM64 guests on Apple Virtualization.framework.
Phoxal was at commit `43a14df878f61493794ba1a48644f7e152b8b1cd`.
The workloads use disposable guests and synthetic inputs.
The [Studio architecture](../../docs/ARCHITECTURE.md#managed-linux-environments-and-transport) defines the production integration gates.
The guest-to-guest application relay results below document a retired execution path.
V1 applications exchange typed ports within their System's single Host.

## Results

| Workload | Observation |
| --- | --- |
| Four guests with separate Zenoh TCP paths | All 1,440 scheduled 1080p RGB8 and Depth16 frame pairs acknowledged at 30 Hz per guest. Worst per-guest frame p95 10.031 ms. |
| Saturated camera traffic | Worst per-guest command p95 10.168 ms with a shared path, 7.411 ms with shared QoS priorities, 2.255 ms with split camera and application paths. |
| Intentionally stalled application reader | Dedicated management acknowledged 150 of 150 requests. Shared management acknowledged 31 of 43. |
| Guest worker restart | First fresh acknowledgement after 5.393 s, including deliberate downtime. The fixture rejected all 18 old-generation probes delivered after reconnect. |
| Guest-to-guest connectivity | All four tested routes worked through a private Mac relay. Direct connections failed on the tested VZ NAT configuration. |
| Confinement and lifecycle | Systemd denied the synthetic file, device and network probes. A VM booted without NIC, shared directory or vsock, read its admitted canary and shut down cleanly. |
| Warm TinyYOLOv2 CPU inference | Four-thread p95 21.469 ms on macOS and 22.714 ms in Ubuntu. Maximum logit difference 0.00000381 for identical inputs. |
| Provisioning | A resolved APT dependency change selected a new image. Rust edits rebuilt incrementally on the existing image. Four retained images reached SSH readiness in about 9 s. |
| Remote IDE | Gateway reached the Linux RustRover backend over SSH. The Mac client's agreement gated interactive editor checks. The guest built and tested the SDK Blinker example and exercised guest LLDB on a separate fixture. |

The raw transport and inference aggregates are in [measurements](measurements.txt) and the paced, stalled and restart runs are described in [transport notes](transport-notes.txt).
Frame timings measure request-to-acknowledgement, and inference timings measure warm ONNX Runtime calls.
The integrated camera runs below exercise the Studio-to-detector pipeline.
Sustained multi-VM model inference remains a separate measurement.

## Run the integrated Studio backend

Use an Apple silicon Mac with the Xcode command-line tools, `qemu-img` from QEMU and the Rust toolchain for the checkout.
From the repository root, install the Linux target for the guest agents and run Studio's setup command.

```sh
rustup target add aarch64-unknown-linux-musl
cargo run --locked -p phoxal-studio -- setup-linux-vm
cargo run --locked -p phoxal-studio -- \
  run "$PHOXAL_EXAMPLES/getting-started/light-strip/blinker/scene.xml" --steps 262
```

Setup verifies the SHA-256 of the pinned Ubuntu 24.04 ARM64 image before converting it.
Studio builds and signs the local launcher and boots two independent copies of the image to install the runtime and builder services.
The builder receives the pinned Rust toolchain.
Studio publishes both seeds and the launcher after both bootstrap boots have shut down successfully.
An unchanged installation is reused on the next setup invocation.
The image is from the [Ubuntu cloud image release of 17 October 2026](https://cloud-images.ubuntu.com/releases/noble/release-20261017/).

Use `setup-linux-vm --ubuntu-image /path/to/ubuntu-24.04-server-cloudimg-arm64.img` to supply a copy of that release.
The builder still uses the Ubuntu and Rust repositories during its first boot.
Set `PHOXAL_STATE_DIR` before setup and Run to use an isolated installation for qualification.
An external test installation can select its signed launcher and stopped seed directories explicitly with `PHOXAL_LINUX_VM_LAUNCHER`, `PHOXAL_LINUX_VM_IMAGE` and `PHOXAL_LINUX_VM_BUILD_IMAGE`.

The simulation guest has a private VirtIO socket and an application disk.
It boots without a virtual network interface or host directory shares.
The camera regression runs the [authored camera Scene](https://github.com/phoxal/examples/blob/9d82cca59e70c8f94bf20380c28fd15483192db1/perception/native-camera/README.md) and drives an indicator from the detector.
The full setup regression installs both seeds from the pinned image in a disposable state directory and runs the authored light strip through build-time and runtime APT dependencies.
One setup using a local copy of the pinned image took 67.69 s on the M5 Pro.
After setup, a warm 17-step camera Run took 0.38 s on macOS and 6.00 s through the installed Linux backend, with matching camera observations and indicator state.
The VM measurement includes both the metadata and simulation boots.

### Periodic callback scheduling

The three-Host regression starts two overlapping stalled callbacks and verifies that Stop reaps the Hosts before reporting Stopped.
On the Apple M5 Pro it observed 0.5 to 0.6 ms on native macOS and 2.8 ms on Ubuntu VMs.
Allowing both replies to time out retired both Hosts at 22 ms of logical time while the healthy Host continued driving its lights.

#### Historical multi-Host application measurements

The four-Host relay fixture filled the Event queue and verified that the surviving readers received all 32 Events in order after both stalled readers retired.
The same regression checks State freshness, Command deadlines and physical indicator output.
On a second Event stream, both readers retire together.
The publisher must reclaim its eight occupied slots and accept all 32 Events to light the indicator.
The final-reader regression passed on native macOS and Ubuntu VMs.

The 300-step cross-Host camera probe used the same local SDK, warm build cache and fixture for both binaries.
Two timed runs per build on the M5 Pro running macOS 26.6.2 produced the following median end-to-end times.
All runs reported matching RGB and depth observations and indicator output, with zero Host faults.

| Backend | Serial periodic dispatch | Bounded parallel dispatch |
| --- | ---: | ---: |
| Native macOS | 3.387 s | 3.343 s |
| Ubuntu VM | 7.108 s | 6.801 s |

### Setup regression

```sh
cargo test --locked -p phoxal-studio --test cli \
  linux_vm_setup_installs_and_discovers_both_seeds -- --ignored --exact
```

The controlled light strip reported identical light values on both backends at 262 and 5,262 steps, with zero Host faults.
The following elapsed ranges cover three runs per backend at each length on an M5 Pro with macOS 26.6.2 and a warm Cargo build cache.
The applications in this comparison used the macOS cross-build path.
The Linux VM elapsed time includes a boot to read Driver metadata and a fresh boot for simulation.

| Logical steps | Local macOS process | Ubuntu VM |
| ---: | ---: | ---: |
| 262 | 0.307–0.323 s | 5.791–7.255 s |
| 5,262 | 0.466–0.468 s | 6.276–7.691 s |

For a two-Host camera comparison, duplicate the camera rig and target in a disposable Scene with the second pair offset by 4 m.
Set the depth camera and the detector's `depth_size` to 1920 × 1080 and scale the depth intrinsics to `960 864 960 540`.
Run 107 steps with each backend.
One warm-cache comparison reached 214 ms of simulated time with matching detections and camera observations from all four streams, and zero Host faults.
Elapsed time including preparation and simulation was 3.65 s on macOS and 13.65 s with Ubuntu guests.
A separate fault injection interrupted the VM's first RGB frame after roughly 1 MiB.
The Run faulted the camera Host at 20 ms of simulated time, and the indicator remained off.

### Provision runtime packages from Cargo

Setup installs the provisioning agent in both seeds.
During package installation Studio boots a disposable copy with networking and a read-only request disk.
The Run boots an offline clone of the resulting runtime image with the captured application disk.

Declare packages in the Cargo manifest of the selected Behavior, Controller, simulation Driver or one of its dependencies.

```toml
[package.metadata.phoxal.requirements.apt]
runtime = ["xxhash", "libxxhash0=0.8.2-2build1"]
```

Use `name` for a package from the configured repositories, or `name=version` for an exact version.
Studio follows the selected Linux Cargo dependency graph, so the hardware-only Driver member stays outside the simulation image.
Studio keys cached images by the seed digest, toolchain and normalized requirements.
Each published image has a `packages.tsv` receipt with the installed versions.
Rust source edits reuse the image, while a different package selection creates another image.
Set `PHOXAL_BUILD_CACHE` to use a fresh cache when comparing installations or refreshing an unpinned requirement.
The `build` list is installed into a separate Linux Cargo builder image.

Run the provisioning regression against the configured seed.

```sh
cargo test --locked -p phoxal-studio --test cli \
  linux_vm_provisions_selected_runtime_packages_and_reuses_the_image -- --ignored --exact
```

### Build with native Linux tools

Setup installs the ARM64 GNU/Linux toolchain and Cargo into the builder seed.
Studio selects Cargo's GNU/Linux dependency graph and builds inside that seed.
Build and runtime requirement lists apply to their respective images.

```toml
[package.metadata.phoxal.requirements.apt]
build = ["pkg-config", "libxxhash-dev"]
runtime = ["xxhash"]
```

The dependency acquisition guest runs Cargo vendoring with network access and its own Cargo home.
It also resolves package graphs and produces the lockfile from the captured manifests and target path stubs.
The offline build receives the vendored sources on a read-only disk and a read-only source snapshot at the original Cargo package paths.
The writable Cargo cache belongs to the prepared application and builder image.
Studio keeps the previous cache if a build fails.
An unchanged capture reuses the verified executable and skips booting the builder.
The simulation guest receives the executable and its runtime packages, without the builder's source share or cache disk.
Linux VM Run reports include `cargo_builds.rebuilt_artifacts` so cold, unchanged and edited builds can be compared.
The light-strip pilot ran a C probe through `pkg-config` and `cc` during its Cargo build, then lit all three emitters in the simulation guest.
A Rust-only edit rebuilt two artifacts using the retained Cargo disk.
An unchanged run reported zero builder commands and completed in 8.76 s in one warm-cache measurement, including the metadata and simulation boots.
An intentional C compiler failure retained the previous successful Cargo disk and surfaced the source diagnostic.

```sh
cargo test --locked -p phoxal-studio --test cli \
  linux_vm_builds_cargo_with_apt_tools_and_reuses_its_native_cache -- --ignored --exact
```

## Reproduce the transport experiment

Build this standalone Rust fixture with `cargo build --release` on the Mac and in each Ubuntu guest.
Allow the Mac to reach three TCP ports on each disposable guest over the isolated bench network.
Use the guest's reachable address in the Mac command and match the application, camera and optional management ports on both ends.

```sh
# Guest
target/release/phoxal-linux-host-qualification node 0.0.0.0:17371 0.0.0.0:17372 qos 0 1 0.0.0.0:17373
# Mac, using the guest's address
target/release/phoxal-linux-host-qualification load "$GUEST_IP:17371" "$GUEST_IP:17372" qos 12 30 "$GUEST_IP:17373"
```

Launch four Mac clients concurrently against four independent guests to reproduce the paced case.
Pass the application address for both paths to share a session.
Omit the management address to share the application session.
Use `PXVM_STALL_STATE=1` on the Mac to leave a State subscription undrained.
Pass a frame rate of `0` to saturate the camera path.
Each frame comprises 10,368,000 bytes plus a sequence header, with one outstanding frame per guest.

## Reproduce the no-network boot

Prepare a disposable Ubuntu ARM64 guest and copy `no-network.sh` and `no-network.service` into it.
The service inspects the device topology and powers the guest off, so enable it only on the disposable disk.
Install and enable it before making the test disk clone.

```sh
sudo install -m 755 no-network.sh /usr/local/bin/pxvm-no-network
sudo install -m 644 no-network.service /etc/systemd/system/
sudo install -d /opt/pxvm-qual
printf '%s\n' 'admitted camera calibration' | sudo tee /opt/pxvm-qual/input.txt >/dev/null
sudo systemctl enable no-network.service
```

Use the guest's EFI variable store and a clone of the stopped disk.

```sh
swiftc -parse-as-library -framework Virtualization NoNetwork.swift -o /tmp/phoxal-no-network
codesign --force --sign - --entitlements ../../crates/runtime/platform/linux-vm/virtualization.entitlements /tmp/phoxal-no-network
/tmp/phoxal-no-network "$GUEST_DISK" "$GUEST_EFI" "$SERIAL_LOG"
```

The launcher waits for the guest to shut down and checks the guest's console marker.
Keep all generated images, guest identities and build output in an ignored local directory.
