//! Captured executables and a common callback interface for a Run.
use crate::runtime::{Error, native};
use phoxal::driver::{Reply, Request};
use phoxal::native::{CameraKey, camera::Layout};
use std::{sync::Arc, time::Duration};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    #[default]
    LinuxVm,
}

impl Mode {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::LinuxVm => "Managed Linux",
        }
    }

    pub(crate) fn transport(self) -> &'static str {
        match self {
            Self::LinuxVm => "linux_vm",
        }
    }
}

#[derive(Clone)]
pub(super) struct Image(Arc<native::linux_vm::Image>);

impl Image {
    pub(super) fn capture(
        bytes: &[u8],
        environment: native::linux_vm::Environment,
    ) -> std::io::Result<Self> {
        native::linux_vm::Image::capture(environment, bytes).map(|image| Self(Arc::new(image)))
    }

    pub(super) fn start(&self, cameras: &[(CameraKey, Layout)]) -> Result<Running, Error> {
        self.0
            .start(cameras)
            .map(|host| Running {
                host,
                startup_timeout: Some(native::linux_vm::STARTUP_TIMEOUT),
            })
            .map_err(|error| Error::Trap(error.to_string()))
    }

    pub(super) fn read_executable(&self) -> std::io::Result<Arc<[u8]>> {
        self.0.read_executable().map(Into::into)
    }
}

pub(super) fn cameras(
    artifact: &super::Artifact,
    root: &crate::resolution::ResolvedRoot,
) -> Result<Vec<(CameraKey, Layout)>, String> {
    use crate::source::{CameraKind, Definition};
    use phoxal::{driver::ResourceKind, native::camera::Format};
    let mut cameras = Vec::new();
    for (slot, entry) in artifact.slots.iter().enumerate() {
        let Definition::Assembly(system) =
            root.definitions[&entry.driver.source].document.definition()
        else {
            return Err("A native camera requires an owning Component or System".into());
        };
        for (resource, descriptor) in entry.metadata.resources.iter().enumerate() {
            if !matches!(
                descriptor.kind,
                ResourceKind::RgbCamera | ResourceKind::DepthCamera
            ) {
                continue;
            }
            let model = system
                .perception_sensors
                .iter()
                .find(|sensor| sensor.id.as_str() == descriptor.joint)
                .and_then(|sensor| sensor.camera)
                .ok_or("Native camera is missing from its captured owner")?;
            let layout = Layout::new(
                model.width,
                model.height,
                match model.kind {
                    CameraKind::Rgb => Format::Rgb8,
                    CameraKind::Depth => Format::Depth16,
                },
                model.intrinsics,
            )
            .map_err(|error| error.to_string())?;
            cameras.push((
                CameraKey {
                    slot: slot as u32,
                    resource: resource as u16,
                },
                layout,
            ));
        }
    }
    if cameras.len() > phoxal::native::MAX_CAMERAS
        || cameras
            .iter()
            .map(|(_, layout)| {
                let [width, height] = layout.dimensions();
                usize::from(width) * usize::from(height)
            })
            .sum::<usize>()
            > phoxal::physical::MAX_NATIVE_CAMERA_PIXELS
    {
        return Err(format!(
            "Native Host camera allocation exceeds {} cameras or {} total pixels",
            phoxal::native::MAX_CAMERAS,
            phoxal::physical::MAX_NATIVE_CAMERA_PIXELS
        ));
    }
    Ok(cameras)
}

pub(super) struct Running {
    pub(super) host: native::Host,
    startup_timeout: Option<Duration>,
}

impl Running {
    pub(super) fn request_fits(&self, request: &Request) -> bool {
        phoxal::native::DriverRequest::from_callback(request)
            .encode()
            .is_ok()
    }

    pub(super) fn call_driver(&mut self, request: &Request) -> Result<Reply, Error> {
        let timeout = self
            .startup_timeout
            .take()
            .unwrap_or(Duration::from_millis(200));
        self.host.call_driver(request, timeout)
    }
}
