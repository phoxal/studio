//! Bridge reviewed Host-local selections into cold Linux GPIO grants.

use std::rc::Rc;

use crate::{
    gpio_inventory::{self, linux::LineRequest},
    gpio_review::{self, Mode},
};

use super::{Binding, Configure, Gpio, GpioLease, GpioOwner, Requirement};

impl GpioOwner {
    /// Resolve explicit bindings against the current Linux inventory and reserve all lines.
    /// The caller owns authorization and target compatibility checks.
    /// Releasing a cold lease closes the claims without configuring the lines.
    pub fn reserve_local(
        &mut self,
        request: &gpio_review::Request,
        selections: &gpio_review::Bindings,
    ) -> Result<GpioLease, String> {
        self.require_available()?;
        let review = gpio_review::review(request, selections, &gpio_inventory::inspect()?)?;
        let mut reserved = Vec::with_capacity(review.bindings.len());
        for selection in review.bindings {
            let line = Rc::new(LineRequest::reserve(&selection)?);
            let mode = selection.mode;
            let configure: Configure = {
                let line = Rc::clone(&line);
                Box::new(move || line.configure(mode))
            };
            let gpio = match mode {
                Mode::Input {} => Gpio::Input(Box::new(move || line.read())),
                Mode::Output { safe } => Gpio::Output {
                    write: Box::new(move |value| line.write(value)),
                    safe,
                },
            };
            reserved.push((
                Binding {
                    requirement: Requirement {
                        occurrence: selection.occurrence,
                        id: selection.requirement,
                    },
                    endpoint: format!("/dev/{}:{}", selection.device, selection.offset),
                    gpio,
                },
                Some(configure),
            ));
        }
        self.admit_reserved(reserved)
    }
}
