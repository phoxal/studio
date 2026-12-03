# Studio distribution

Studio and its CLI ship together in `Phoxal-Studio-macos-arm64.zip` for Apple silicon.
The packaged CLI lives at `Phoxal.app/Contents/MacOS/phoxal-studio`.
The app includes the STEP and parametric CAD worker, the pinned Library and SDK, and the tools for preparing managed Linux.
The package declares macOS 15 as its minimum deployment target.
Record the macOS versions actually exercised in release qualification.

## Local package qualification

On an Apple silicon Mac, install the Xcode command-line tools, Rust, the `aarch64-unknown-linux-musl` Rust target, CMake, Ninja, and jq.
Run these commands from the Studio repository root.

~~~sh
sh scripts/bundle.sh "$LIBRARY_TAG" "$LIBRARY_COMMIT"
sh scripts/check-macos-bundle.sh target/release/Phoxal.app "$STUDIO_TAG" "$LIBRARY_TAG" "$LIBRARY_COMMIT"
~~~

The bundle script verifies the Open Cascade and RapidJSON source archive hashes, builds the OCCT toolkits needed by Studio, and records the sources and license notices in the app.
The CAD worker loads its libraries from inside the app.
The package check exercises the CLI version, offline Library lookup, the VM tool checksums, and exact CAD reconstruction and STEP export with a fresh Studio profile.
Use a suitable Apple silicon Mac to open an extracted candidate in Studio and run a managed Scenario from Examples before publishing the release.

## GitHub Releases

The alpha release workflow runs for a `v1.0.0-alpha.N` tag that matches the Studio Cargo package and points to a commit on `main`.
It verifies the exact public Library pin from `.github/library-release.env` before compiling the application.
CI uses the same pin for workspace qualification.
The current alpha uses ad hoc signatures for the app, launcher, CAD worker and bundled libraries.
The launcher is signed before its verification receipt is written, and the outer app bundle is signed last.
The workflow verifies the signatures and executes the CLI, offline Library lookup and CAD export from the extracted ZIP.
The alpha has no Apple notarization ticket, and macOS may require users to approve Phoxal individually in Privacy & Security. [Apple’s guidance for opening downloaded apps](https://support.apple.com/en-us/102445)

GitHub receives a draft release with the ZIP and its SHA-256 checksum.
Use the draft asset for manual first launch from a browser download, native CAD and a managed Scenario on a suitable Mac.
Add the qualified system requirements and known limitations to the release notes before making the draft public.
The Studio website reads the published release metadata.
