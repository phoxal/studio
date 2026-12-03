# Embedded Phoxal identity

The Kinetic wordmark and companion application mark are exact copies of the maintainer-owned website master artwork, acquired 29 October 2026.
Studio embeds them and has no runtime or build dependency on the website checkout.
Inter Regular and Semibold are static TrueType instances of the website's Inter variable font at weights 400 and 600, with optical size 14 where available.
They were extracted with FontTools; the SIL Open Font License is included as `inter-OFL.txt`.
No font is downloaded or installed at application startup.

Source Inter WOFF2 SHA256: `dd8a4575be9806105ac3decd02805cd2782fe7c05abb02c582316bc436ce03ae`.

- `Inter-Regular.ttf`: `74d5b00cabc057e463f43918dfd056d5bfef0fe743cf7e6b554cabddc7e8a907`
- `Inter-SemiBold.ttf`: `8b1aef94f56a24a1e602f9b2bb8f02c60fdc57f566037e851db3907d46ed0177`
- `inter-OFL.txt`: `5dd548d31a85f756e01d63e00d7faf1e324103ed3e9102fcbbabf2cc2db6dd39`
- `phoxal-icon.png`: `f8661dfd1c01ccd35fdd90106cc596ab1de44d545be617edbeb52302a034511d`
- `phoxal-wordmark.png`: `cf6feecb0be22f1ba09366faa7f22b5f15e1244f59eb1924392360523db172de`

## Interface icons

The interface uses official Lucide SVG artwork from the upstream project.
The original SVGs and license are bundled under `lucide/`, with the pinned upstream commit and per-file SHA-256 hashes in `lucide/provenance.json`.
The application renders those exact shapes at the current display density and applies its shared palette as a tint.
No network access or icon font installation is required at startup.
The shared icon controls provide accessible names, hover help and keyboard focus within the current workbench.

## Code editor artwork

The chooser embeds original vendor artwork for application identification, without a network dependency at startup.
The names and marks remain the property of their respective owners and do not imply endorsement.

- `editors/rustrover.svg`: [JetBrains RustRover icon](https://resources.jetbrains.com/storage/products/company/brand/logos/RustRover_icon.svg).
- `editors/vscode.svg`: original `vscode.svg` from Microsoft's [official icon archive](https://code.visualstudio.com/assets/branding/visual-studio-code-icons.zip), used according to its [brand guidelines](https://code.visualstudio.com/brand).
- `editors/zed.svg`: original [Zed repository artwork](https://github.com/zed-industries/zed/blob/main/assets/images/zed_logo.svg), displayed in its original black on white according to the [brand guidelines](https://zed.dev/brand).

The `workshop-sphere.svg`, `workshop-cylinder.svg`, `workshop-battery.svg`, `workshop-pop-out.svg` and `workshop-dock.svg` symbols are repository-authored geometric artwork.
The `workshop-point-distance.svg` and `workshop-clearance.svg` symbols identify the two Design measurement modes.
They use the shared icon stroke and sizing, and are separate from the vendored Lucide artwork and its provenance manifest.
