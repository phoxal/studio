use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidModule(String),
    Trap(String),
    Bounds,
    Retired,
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidModule(s) => {
                write!(f, "Host application or callback is incompatible: {s}")
            }
            Self::Trap(s) => write!(
                f,
                "Host execution failed and this instance was retired: {s}"
            ),
            Self::Bounds => f.write_str("Host request, reply, or deadline is out of bounds"),
            Self::Retired => {
                f.write_str("This Host instance faulted. Prepare an explicit restart.")
            }
        }
    }
}
impl core::error::Error for Error {}
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) type Result<T> = core::result::Result<T, Error>;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn module_error(e: impl fmt::Display) -> Error {
    Error::InvalidModule(e.to_string())
}
