//! Shared image encoding and atomic publication for viewport and camera captures.
use image::{ExtendedColorType, ImageEncoder, RgbImage, codecs::png::PngEncoder};
use std::{
    io::{self, Write as _},
    path::Path,
};

pub(crate) const MAX_WINDOW_PIXELS: usize = 24 * 1024 * 1024;
pub(crate) const MAX_PNG_BYTES: usize = 4 * MAX_WINDOW_PIXELS + 1024 * 1024;

pub(crate) fn encode(image: &RgbImage) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            image.as_raw(),
            image.width(),
            image.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|error| error.to_string())?;
    if png.len() > MAX_PNG_BYTES {
        return Err("The viewport PNG exceeds the capture size limit".into());
    }
    Ok(png)
}

pub(crate) fn require_new(output: &Path) -> Result<(), String> {
    if output.extension().and_then(|ext| ext.to_str()) != Some("png") {
        return Err("Choose a filename ending in .png".into());
    }
    match output.symlink_metadata() {
        Ok(_) => Err(format!("A file already exists at {}", output.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("{}: {error}", output.display())),
    }
}

pub(crate) fn publish(output: &Path, png: &[u8]) -> Result<(), String> {
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut temporary =
        tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    temporary
        .write_all(png)
        .map_err(|error| error.to_string())?;
    temporary
        .persist_noclobber(output)
        .map_err(|error| format!("{}: {}", output.display(), error.error))?;
    Ok(())
}
