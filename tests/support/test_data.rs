//! Runtime access to the Library and Examples used by cross-repository tests.
use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub(crate) fn path(relative: impl AsRef<Path>) -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = PathBuf::from(std::env::var_os("PHOXAL_TEST_DATA_DIR").expect(
            "Set PHOXAL_TEST_DATA_DIR to the directory containing the Examples and Library inputs.",
        ));
        assert!(
            root.join("examples").is_dir() && root.join("library").is_dir(),
            "{} must contain the Examples and Library inputs as examples/ and library/.",
            root.display()
        );
        root.canonicalize()
            .expect("resolve the test data directory")
    })
    .join(relative)
}
