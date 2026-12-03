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

The release workflow runs for a version tag that matches the Studio Cargo package and points to a commit on `main`.
It verifies the exact public Library pin from `.github/library-release.env` before compiling the application.
CI uses the same pin for workspace qualification.
Configure the following secrets in the repository’s `macos-release` environment.

| Secret | Value |
| --- | --- |
| `APPLE_CERTIFICATE_BASE64` | Base64-encoded Developer ID Application certificate and private key in a PKCS#12 archive |
| `APPLE_CERTIFICATE_PASSWORD` | Archive password |
| `APPLE_NOTARY_KEY_BASE64` | Base64-encoded App Store Connect notarization API private key |
| `APPLE_NOTARY_KEY_ID` | Notarization API key ID |
| `APPLE_NOTARY_ISSUER` | App Store Connect issuer ID |

The workflow signs the VM launcher with its Virtualization entitlement before calculating the tool receipt.
It also signs the CAD worker and libraries and applies the outer app signature last.
It notarizes the signed app, staples the accepted ticket, and then verifies the app extracted from the final ZIP. [Apple distribution signing](https://developer.apple.com/documentation/xcode/creating-distribution-signed-code-for-the-mac/) · [Apple notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)

GitHub receives a draft release with the ZIP and its SHA-256 checksum.
Use the draft asset for native app, CAD, and managed Scenario qualification on a suitable Mac.
Add the qualified system requirements and known limitations to the release notes before making the draft public.
The Studio website reads the published release metadata.
